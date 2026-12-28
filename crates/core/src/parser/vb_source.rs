//! What tree-sitter-vb-dotnet does not read, kept out of its way and read from
//! the text, which VB.NET lays out by lines.
//!
//! The grammar has no enum inside a type or with an underlying type, no
//! `Inherits` or `Implements` on the lines after a type's, no `(Of T)` after a
//! member's name and no `Implements` after its signature, and takes each for
//! an error that runs into what follows: an enum's members are read as fields
//! of the type around it, and `As Double Implements IShape.Area` as the type
//! `hape.Area`. [`blanked`] puts spaces in their place, which leaves every
//! other byte where it was; [`enums`], [`heritage`] and [`header`] read them.
//! The grammar also takes a name apart that starts with a word of its own;
//! [`blanked`] gives those another first letter.

use crate::entities::{Entity, Enum, SourceLocation};
use regex::Regex;
use std::ops::Range;
use std::sync::LazyLock;
use time::OffsetDateTime;
use uuid::Uuid;

/// `Public Enum Color As Integer`, with the attributes on its line.
static ENUM: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(
        r"(?i)^\s*(?:<[^>]*>\s*)?(?:(?:Public|Private|Protected|Friend|Shadows)\s+)*Enum\s+\[?(\w+)\]?(?:\s+As\s+([\w.]+))?",
    )
    .expect("valid pattern")
});
static END_ENUM: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^\s*End\s+Enum\b").expect("valid pattern"));
/// The head of a member with a signature, up to its name.
static MEMBER: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^[^'\x22]*?\b(?:Function|Sub|Property|Event)\s+\[?\w+\]?")
        .expect("valid pattern")
});

/// The words the grammar reads wherever a name starts with one: `note` as
/// `Not e`, and `newCart` as `New Cart`. In order.
const WORDS: &[&str] = &[
    "addhandler",
    "addressof",
    "and",
    "andalso",
    "as",
    "async",
    "binary",
    "boolean",
    "byref",
    "byte",
    "byval",
    "call",
    "case",
    "catch",
    "char",
    "class",
    "compare",
    "const",
    "continue",
    "date",
    "decimal",
    "default",
    "delegate",
    "dim",
    "do",
    "double",
    "each",
    "else",
    "elseif",
    "end",
    "enum",
    "event",
    "exit",
    "explicit",
    "false",
    "finally",
    "for",
    "friend",
    "function",
    "get",
    "goto",
    "if",
    "implements",
    "imports",
    "in",
    "infer",
    "inherits",
    "integer",
    "interface",
    "is",
    "isnot",
    "iterator",
    "like",
    "long",
    "loop",
    "mod",
    "module",
    "mustinherit",
    "mustoverride",
    "namespace",
    "narrowing",
    "new",
    "next",
    "not",
    "nothing",
    "notinheritable",
    "notoverridable",
    "object",
    "of",
    "off",
    "on",
    "option",
    "optional",
    "or",
    "orelse",
    "overloads",
    "overridable",
    "overrides",
    "paramarray",
    "partial",
    "preserve",
    "private",
    "property",
    "protected",
    "public",
    "raiseevent",
    "readonly",
    "redim",
    "rem",
    "removehandler",
    "return",
    "select",
    "set",
    "shadows",
    "shared",
    "short",
    "single",
    "static",
    "step",
    "strict",
    "string",
    "structure",
    "sub",
    "synclock",
    "text",
    "then",
    "throw",
    "to",
    "true",
    "try",
    "typeof",
    "until",
    "using",
    "when",
    "while",
    "widening",
    "with",
    "withevents",
    "writeonly",
    "xor",
];

/// The first letter that the names [`split_names`] finds get in place of
/// theirs, which no word of the grammar starts with.
const HARMLESS: u8 = b'q';

/// Where the names in `content` start that the grammar takes apart, as each
/// starts with a word of its own.
fn split_names(content: &str) -> Vec<usize> {
    let mut found = Vec::new();
    let bytes = content.as_bytes();
    let is_name = |byte: u8| byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii();
    let (mut at, mut in_string) = (0, false);
    while at < bytes.len() {
        match bytes[at] {
            b'"' => in_string = !in_string,
            b'\n' => in_string = false,
            b'\'' if !in_string => {
                at += bytes[at..].iter().take_while(|&&b| b != b'\n').count();
                continue;
            }
            byte if !in_string && is_name(byte) => {
                let length = bytes[at..].iter().take_while(|&&b| is_name(b)).count();
                let name = content.get(at..at + length).unwrap_or_default();
                if is_split(name) {
                    found.push(at);
                }
                at += length;
                continue;
            }
            _ => {}
        }
        at += 1;
    }
    found
}

/// Whether `name` starts with one of [`WORDS`] and is none.
fn is_split(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    let is_word = |word: &str| WORDS.binary_search(&word).is_ok();
    !is_word(&name)
        && name
            .char_indices()
            .skip(2)
            .any(|(end, _)| is_word(&name[..end]))
}

/// An enum's lines, attributes on lines of their own before it included.
struct EnumLines<'c> {
    name: &'c str,
    backed_by: Option<&'c str>,
    /// Its bytes, without the last line's end.
    bytes: Range<usize>,
    first_line: u32,
    lines: Vec<&'c str>,
}

fn enum_lines(content: &str) -> Vec<EnumLines<'_>> {
    let mut found = Vec::new();
    let mut open: Option<EnumLines> = None;
    // Where the attributes just before a line start, with their lines.
    let mut attributes: Option<(usize, u32)> = None;
    let mut at = 0;
    for (number, line) in (1u32..).zip(content.split_inclusive('\n')) {
        let start = at;
        at += line.len();
        let line = line.trim_end();
        if let Some(mut current) = open.take() {
            if END_ENUM.is_match(line) {
                current.bytes.end = start + line.len();
                found.push(current);
            } else {
                current.lines.push(line);
                open = Some(current);
            }
            continue;
        }
        if let Some(head) = ENUM.captures(line) {
            let (from, first_line) = attributes.take().unwrap_or((start, number));
            open = Some(EnumLines {
                name: head.get(1).map_or("", |name| name.as_str()),
                backed_by: head.get(2).map(|ty| ty.as_str()),
                bytes: from..from,
                first_line,
                lines: Vec::new(),
            });
        }
        let trimmed = line.trim();
        if trimmed.starts_with('<') && trimmed.trim_end_matches([' ', '_']).ends_with('>') {
            attributes.get_or_insert((start, number));
        } else {
            attributes = None;
        }
    }
    found
}

/// The enums of `content`, wherever they are declared.
pub(super) fn enums(content: &str, file: &str) -> Vec<Entity> {
    let now = OffsetDateTime::now_utc();
    enum_lines(content)
        .into_iter()
        .map(|found| {
            let variants: Vec<&str> = found
                .lines
                .iter()
                .filter_map(|line| {
                    let line = line.trim_start().trim_start_matches('[');
                    let end = line
                        .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                        .unwrap_or(line.len());
                    (end > 0).then(|| &line[..end])
                })
                .collect();
            let text = &content[found.bytes.clone()];
            let start = found.bytes.start + (text.len() - text.trim_start().len());
            let line_start = content[..start].rfind('\n').map_or(0, |at| at + 1);
            let last = text.rsplit('\n').next().unwrap_or(text);
            let column = |bytes: usize| u32::try_from(bytes).unwrap_or(0);
            let lines = u32::try_from(text.matches('\n').count()).unwrap_or(0);
            Entity::Enum(Enum {
                id: Uuid::new_v4(),
                name: found.name.to_string(),
                file_path: file.to_string(),
                body: content[start..found.bytes.end].to_string(),
                location: SourceLocation {
                    start_line: found.first_line,
                    start_column: column(start - line_start),
                    end_line: found.first_line + lines,
                    end_column: column(last.len()),
                },
                language: "vb_net".to_string(),
                variants: Some(serde_json::json!(variants)),
                parent_class: None,
                backed_type: found.backed_by.map(str::to_string),
                implements: None,
                methods: None,
                docstring: None,
                created_at: now,
                updated_at: now,
            })
        })
        .collect()
}

/// What a line of a type's `Inherits` and `Implements` names, and whether it
/// implements it. Both words are reserved, so no member starts with one.
fn heritage_line(line: &str) -> Option<(&str, bool)> {
    let (keyword, types) = line.trim().split_once(char::is_whitespace)?;
    if keyword.eq_ignore_ascii_case("Inherits") {
        Some((types, false))
    } else if keyword.eq_ignore_ascii_case("Implements") {
        Some((types, true))
    } else {
        None
    }
}

/// The supertypes the lines below the first of `declaration`, a type's, name,
/// each by its last segment without type arguments, with what qualifies it,
/// and whether it implements them.
pub(super) fn heritage(declaration: &str) -> impl Iterator<Item = (&str, Option<String>, bool)> {
    declaration
        .lines()
        .skip(1)
        .filter(|line| {
            let line = line.trim_start();
            !line.is_empty() && !line.starts_with('\'')
        })
        .map_while(heritage_line)
        .flat_map(|(types, implemented)| {
            let types = types.split('\'').next().unwrap_or(types);
            types.split(',').filter_map(move |ty| {
                let ty = ty.split('(').next().unwrap_or(ty);
                let (path, name) = match ty.trim().rsplit_once('.') {
                    Some((path, name)) => (Some(path.to_string()), name),
                    None => (None, ty.trim()),
                };
                (!name.is_empty() && !name.ends_with(')')).then_some((name, path, implemented))
            })
        })
}

/// `content` without its enums and its `Inherits` and `Implements` lines, and
/// without the type parameters and the `Implements` of its members, and with
/// another first letter in the names the grammar takes apart; `None` when it
/// has none of them.
pub(super) fn blanked(content: &str) -> Option<String> {
    let mut out: Vec<Range<usize>> = enum_lines(content)
        .into_iter()
        .map(|found| found.bytes)
        .collect();
    let mut at = 0;
    for line in content.split_inclusive('\n') {
        let start = at;
        at += line.len();
        if heritage_line(line).is_some() {
            out.push(start..at);
            continue;
        }
        let Some(head) = MEMBER.find(line) else {
            continue;
        };
        let after = start + head.end();
        if let Some(generic) = type_parameters(&content[after..]) {
            out.push(after..after + generic);
        }
        let member = header(&content[after..]);
        if let Some(clause) = member.implements {
            let from = clause.as_ptr() as usize - content.as_ptr() as usize;
            out.push(from - "implements ".len()..from + clause.len());
        }
    }
    let split = split_names(content);
    if out.is_empty() && split.is_empty() {
        return None;
    }
    let mut blanked = content.as_bytes().to_vec();
    for at in split {
        blanked[at] = HARMLESS;
    }
    for range in out {
        for byte in &mut blanked[range] {
            if !matches!(byte, b'\n' | b'\r') {
                *byte = b' ';
            }
        }
    }
    String::from_utf8(blanked).ok()
}

/// What follows a member's name on its line.
#[derive(Debug, Default, PartialEq, Eq)]
pub(super) struct Header<'c> {
    /// `(cart As Cart)`.
    pub(super) parameters: Option<&'c str>,
    /// `List(Of Cart)`, of `As List(Of Cart)`.
    pub(super) gives: Option<&'c str>,
    /// `IShape.Area`, of `Implements IShape.Area`.
    pub(super) implements: Option<&'c str>,
}

/// Reads what follows a member's name: `after` starts just after it.
pub(super) fn header(after: &str) -> Header<'_> {
    let mut rest = &after[type_parameters(after).unwrap_or(0)..];
    let mut read = Header::default();
    if rest.trim_start_matches(' ').starts_with('(') {
        rest = rest.trim_start_matches(' ');
        let end = closing(rest).unwrap_or(rest.len());
        read.parameters = Some(&rest[..end]);
        rest = &rest[end..];
    }
    // The rest of the line, and of those a ` _` continues it on.
    let mut end = 0;
    for line in rest.split_inclusive('\n') {
        end += line.len();
        if !line.trim_end().ends_with(" _") {
            break;
        }
    }
    let line = &rest[..end];
    let line = line.split('\'').next().unwrap_or(line).trim_end();
    // Lower-cased as VB.NET's words are of any case; every offset stays.
    let words = line.to_ascii_lowercase();
    let implements = words.find(" implements ");
    let handles = words.find(" handles ");
    if let Some(at) = implements {
        let from = at + " implements ".len();
        read.implements = Some(line[from..].trim_end()).filter(|clause| !clause.is_empty());
    }
    let signature = &line[..implements
        .into_iter()
        .chain(handles)
        .min()
        .unwrap_or(line.len())];
    let given = signature.trim_start();
    if given.len() > 3 && given.is_char_boundary(3) && given[..3].eq_ignore_ascii_case("as ") {
        let given = given[3..].split(" = ").next().unwrap_or_default().trim();
        read.gives = Some(given).filter(|given| !given.is_empty());
    }
    read
}

/// How far the type parameters `text` starts with go (`(Of T)`).
fn type_parameters(text: &str) -> Option<usize> {
    let inside = text.strip_prefix('(')?.trim_start();
    (inside.len() > 3 && inside.is_char_boundary(3) && inside[..3].eq_ignore_ascii_case("of "))
        .then(|| closing(text))
        .flatten()
}

/// Just after the parenthesis that closes the one `text` starts with.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut quoted = false;
    for (at, c) in text.char_indices() {
        match c {
            '"' => quoted = !quoted,
            '(' if !quoted => depth += 1,
            ')' if !quoted => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(at + 1);
                }
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_header_is_what_follows_the_name() {
        let read = |after| {
            let header = header(after);
            (header.parameters, header.gives, header.implements)
        };
        assert_eq!(
            read(
                "(Of T As IComparable)(items As List(Of T)) As List(Of T) Implements IShape.All ' all\n"
            ),
            (
                Some("(items As List(Of T))"),
                Some("List(Of T)"),
                Some("IShape.All")
            )
        );
        assert_eq!(
            read("(a As Integer) As (quotient As Integer, rest As Integer)\n    Dim q = 1\n"),
            (
                Some("(a As Integer)"),
                Some("(quotient As Integer, rest As Integer)"),
                None
            )
        );
        assert_eq!(
            read("(Optional by As String = \")\") Handles Button.Click\n"),
            (Some("(Optional by As String = \")\")"), None, None)
        );
        assert_eq!(read(" As Integer = 3\n"), (None, Some("Integer"), None));
    }

    #[test]
    fn a_types_heritage_is_on_the_lines_below_it() {
        let source = "\
Public Class Circle
    Inherits Shapes.Base(Of Integer) ' the base

    ' and
    implements IDrawable, IEquatable(Of Circle)
    Private implementsNothing As Integer
    Implements INone
End Class
";
        assert_eq!(
            heritage(source).collect::<Vec<_>>(),
            [
                ("Base", Some("Shapes".to_string()), false),
                ("IDrawable", None, true),
                ("IEquatable", None, true)
            ]
        );
        let blanked = blanked(source).expect("something to blank");
        assert_eq!(blanked.len(), source.len());
        assert!(!blanked.contains("Shapes") && blanked.contains("qmplementsNothing"));
    }

    #[test]
    fn a_name_that_starts_with_a_word_of_the_grammars_is_kept_whole() {
        let source = "Sub Take(note As String)
    Dim newCart = NewCart(note, \"note\") ' note
    If Not isOpen AndAlso orders IsNot Nothing Then Notify(Cart.Total)
End Sub
";
        assert_eq!(
            blanked(source).as_deref(),
            Some(
                "Sub Take(qote As String)
    Dim qewCart = qewCart(qote, \"note\") ' note
    If Not qsOpen AndAlso qrders IsNot Nothing Then qotify(Cart.qotal)
End Sub
"
            )
        );
        assert!(WORDS.is_sorted());
    }

    #[test]
    fn enums_are_read_and_blanked_wherever_they_are() {
        let source = "\
Public Class Shop
    <Flags()>
    Public Enum Rights As Integer
        None = 0 ' nothing
        Read = 1
    End Enum
    Public Function Area() As Double Implements IShape.Area
        Return 1
    End Function
End Class
";
        let found = enums(source, "Shop.vb");
        let [Entity::Enum(rights)] = found.as_slice() else {
            panic!("{found:?}");
        };
        assert_eq!(rights.name, "Rights");
        assert_eq!(rights.backed_type.as_deref(), Some("Integer"));
        assert_eq!(rights.variants, Some(serde_json::json!(["None", "Read"])));
        assert_eq!(
            (rights.location.start_line, rights.location.end_line),
            (2, 6)
        );
        assert_eq!(rights.location.start_column, 4);
        assert!(rights.body.starts_with("<Flags()>") && rights.body.ends_with("End Enum"));

        let blanked = blanked(source).expect("something to blank");
        assert_eq!(blanked.len(), source.len());
        assert!(!blanked.contains("Enum") && !blanked.contains("Implements"));
        assert!(blanked.contains("Public Function Area() As Double  "));
        assert_eq!(blanked.lines().count(), source.lines().count());
        assert_eq!(super::blanked("Class A\nEnd Class\n"), None);
    }
}
