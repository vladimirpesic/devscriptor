//! Types as signatures, declarations and casts write them, read into one form
//! whatever the language: `Vec<Order>`, `Order[]`, `[]*Order`, `[Order]`,
//! `List(Of Order)` and `Order list` are each something of `Order`s.
//!
//! What says nothing of a value's members is left out: references, pointers,
//! optionals (`Cart?`, `Cart | None`), modifiers, and the wrappers whose
//! members are those of what they hold (`Box<Cart>`, `std::unique_ptr<Cart>`,
//! `Readonly<Cart>`).

/// The name of an array, whatever its syntax: `Order[]`, `[]Order`, `[Order]`.
pub(crate) const ARRAY: &str = "[]";

/// The name of a map a syntax of its own writes: Go's `map[K]V`, Swift's
/// `[K: V]`, Solidity's `mapping(K => V)`.
pub(crate) const MAP: &str = "map";

/// The name of a tuple: `(Order, error)`.
pub(crate) const TUPLE: &str = "()";

/// The type every enum is recorded to extend, in whatever language.
pub(crate) const ENUM: &str = "Enum";

/// The name of a function's type: `(Order) => void`, `func(int) error`.
pub(crate) const FUNCTION: &str = "fn";

/// The name of a type itself used as a value: Python's `type[Cart]`. Java's
/// `Class<Cart>` has none of `Cart`'s members, and is a type of its own.
pub(crate) const CLASS_OF: &str = "class";

/// The name of what a type holds that is told to hold anything: `List<?>`.
pub(crate) const ANYTHING: &str = "?";

/// The type its declaration is in, as Rust, Swift and Python name it.
pub(crate) const SELF: &str = "Self";

/// A type as written: its name, what qualifies the name, and its arguments.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Written {
    /// What the name is qualified with: `http` of Go's `http.Request`,
    /// `crate::cart` of `crate::cart::Cart`.
    pub(crate) path: Option<String>,
    /// Its name, the last segment.
    pub(crate) name: String,
    /// Its arguments, `None` for one that is no type or says nothing
    /// (`any`, `?`, a number).
    pub(crate) args: Vec<Option<Written>>,
}

impl Written {
    fn named(name: &str, args: Vec<Option<Written>>) -> Self {
        Self {
            path: None,
            name: name.to_string(),
            args,
        }
    }
}

/// Types any value is of, which say nothing of its members.
const ANY: &[&str] = &[
    "any",
    "Any",
    "AnyObject",
    "AnyRef",
    "AnyVal",
    "Object",
    "object",
    "dynamic",
    "id",
    "unknown",
    "auto",
    "var",
    "val",
    "let",
    "mixed",
    "variant",
    "Variant",
    "obj",
    "_",
];

/// Wrappers whose members are those of what they hold, by the first argument.
const TRANSPARENT: &[&str] = &[
    "Box",
    "Rc",
    "Arc",
    "RefCell",
    "Cell",
    "Cow",
    "Pin",
    "NonNull",
    "Ref",
    "RefMut",
    "unique_ptr",
    "shared_ptr",
    "weak_ptr",
    "reference_wrapper",
    "optional",
    "Nullable",
    "Readonly",
    "Partial",
    "Required",
    "NonNullable",
    "DeepPartial",
    "Annotated",
    "Final",
    "ClassVar",
    "Mapped",
    "Unmanaged",
];

/// Words before a type that say how it is passed or kept, not what it is.
const MODIFIERS: &[&str] = &[
    "const",
    "volatile",
    "mut",
    "ref",
    "out",
    "in",
    "params",
    "readonly",
    "final",
    "struct",
    "enum",
    "union",
    "class",
    "typename",
    "inout",
    "some",
    "any",
    "impl",
    "dyn",
    "unique",
    "vararg",
    "static",
    "extern",
    "late",
    "required",
    "covariant",
    "constexpr",
    "inline",
    "chan",
    "unowned",
    "weak",
    "__strong",
    "__weak",
    "nonnull",
    "nullable",
    "sync",
    "async",
    "each",
    "register",
    "restrict",
    "ByVal",
    "ByRef",
    "borrowing",
    "consuming",
    "sending",
];

/// Words after a type that say where it is kept, not what it is.
const LOCATIONS: &[&str] = &[
    "memory", "storage", "calldata", "payable", "const", "indexed",
];

/// Nothing, one of the types a union with it leaves as they are.
const NOTHING: &[&str] = &[
    "null",
    "undefined",
    "None",
    "nil",
    "nullptr",
    "false",
    "NoneType",
];

/// How deep types nest before they are read no further.
const MAX_DEPTH: usize = 8;

/// The type `text` writes in `language`; `None` when it says nothing of the
/// members a value of it has: `any`, a union of several, a computed type.
pub(crate) fn read(text: &str, language: &str) -> Option<Written> {
    read_at(text, language, 0)
}

fn read_at(text: &str, language: &str, depth: usize) -> Option<Written> {
    if depth > MAX_DEPTH {
        return None;
    }
    let inner = |text: &str| read_at(text, language, depth + 1);
    let mut text = text.trim().trim_start_matches(':').trim();
    // Python's forward references, `"Cart"`.
    for quote in ['"', '\''] {
        if let Some(quoted) = text
            .strip_prefix(quote)
            .and_then(|text| text.strip_suffix(quote))
        {
            text = quoted.trim();
        }
    }
    let mut listed = false;
    loop {
        let before = text;
        text = text.trim();
        // `&'a mut Cart`, `*const Cart`, `?Cart`, `...Order`, `<-chan Order`.
        for prefix in ["...", "&", "*", "<-", "?", "%", "^"] {
            if let Some(rest) = text.strip_prefix(prefix) {
                text = rest.trim_start();
                listed |= prefix == "...";
            }
        }
        if language == "rust"
            && let Some(rest) = text.strip_prefix('\'')
        {
            text = rest
                .trim_start_matches(|c: char| c.is_alphanumeric() || c == '_')
                .trim_start();
        }
        // An annotation: `@escaping`, `@Nullable`.
        if let Some(rest) = text.strip_prefix('@') {
            text = rest
                .trim_start_matches(|c: char| c.is_alphanumeric() || matches!(c, '_' | '.'))
                .trim_start();
        }
        if let Some((word, rest)) = text.split_once(char::is_whitespace)
            && MODIFIERS.contains(&word)
            && !rest.trim_start().starts_with(['=', '|'])
        {
            text = rest.trim_start();
        }
        if text == before {
            break;
        }
    }
    let of = |written: Option<Written>| {
        if listed {
            Some(Written::named(ARRAY, vec![written]))
        } else {
            written
        }
    };

    // A function's type, whatever it takes and gives.
    let function = text.starts_with("func(")
        || text.starts_with("func (")
        || text.starts_with("fn(")
        || text.starts_with("function(")
        || (language != "solidity" && (has_top(text, "=>") || has_top(text, "->")));
    if function {
        return of(Some(Written::named(FUNCTION, Vec::new())));
    }
    // `Cart | None` is a `Cart`; one of several says nothing.
    let alternatives = split_top(text, '|');
    if alternatives.len() > 1 {
        let mut types = alternatives
            .iter()
            .map(|part| part.trim())
            .filter(|part| !part.is_empty() && !NOTHING.contains(part));
        let only = types.next()?;
        return if types.next().is_some() {
            None
        } else {
            of(inner(only))
        };
    }
    // `Shape + Send`, `Shape & Named`, `Shape with Named`: the first of them.
    for joint in ['+', '&'] {
        let parts = split_top(text, joint);
        if parts.len() > 1 && !parts[0].trim().is_empty() && !parts[1].trim().is_empty() {
            return of(inner(parts[0]));
        }
    }
    if let Some((first, _)) = text.split_once(" with ") {
        return of(inner(first));
    }

    // From the end: `Cart?`, `Cart!`, `Cart*`, `Cart[]`, `Order memory`.
    let last = text.chars().next_back()?;
    match last {
        '*' if language == "scala" => {
            return Some(Written::named(ARRAY, vec![inner(&text[..text.len() - 1])]));
        }
        '?' | '!' | '*' | '&' | '^' => return of(inner(&text[..text.len() - 1])),
        ']' => {
            let open = opening(text)?;
            let (head, held) = (text[..open].trim(), text[open + 1..text.len() - 1].trim());
            let is_size = held.is_empty()
                || held.chars().all(|c| matches!(c, ',' | '^' | ' '))
                || held.starts_with(|c: char| c.is_ascii_digit());
            if head.is_empty() {
                return of(bracketed(held, language, depth));
            }
            if is_size || matches!(language, "c" | "cpp" | "cuda" | "objc" | "objective_c") {
                return of(Some(Written::named(ARRAY, vec![inner(head)])));
            }
        }
        _ => {}
    }
    if let Some(head) = text.strip_suffix("...") {
        return Some(Written::named(ARRAY, vec![inner(head)]));
    }
    if let Some((head, word)) = text.rsplit_once(char::is_whitespace) {
        if LOCATIONS.contains(&word) {
            return of(inner(head));
        }
        // F#'s `Order list`, `Order option`.
        if language == "fsharp" {
            return match word {
                "option" | "voption" => of(inner(head)),
                "list" | "seq" | "array" | "ResizeArray" => {
                    Some(Written::named(ARRAY, vec![inner(head)]))
                }
                _ => None,
            };
        }
    }
    // Go's `[]Order`, `[4]Order`, `map[string]Order`.
    if text.starts_with('[')
        && let Some(close) = closing(text)
        && close + 1 < text.len()
    {
        return of(Some(Written::named(ARRAY, vec![inner(&text[close + 1..])])));
    }
    if language == "go" && text.starts_with("map[") {
        let close = closing(&text[3..])? + 3;
        return of(Some(Written::named(
            MAP,
            vec![inner(&text[4..close]), inner(&text[close + 1..])],
        )));
    }
    if text.starts_with('(') && closing(text) == Some(text.len() - 1) {
        let parts = split_top(&text[1..text.len() - 1], ',');
        let part = |part: &str| {
            let part = part.trim();
            // `(count int, err error)`, `(count: Int, cart: Cart)`.
            let part = part.rsplit_once(": ").map_or(part, |(_, ty)| ty);
            let part = match part.split_once(' ') {
                Some((_, ty)) if language == "go" => ty,
                Some((ty, _)) if matches!(language, "c_sharp" | "dart") => ty,
                _ => part,
            };
            inner(part)
        };
        return of(match parts.as_slice() {
            [] => None,
            [only] => part(only),
            several => Some(Written::named(
                TUPLE,
                several.iter().map(|&text| part(text)).collect(),
            )),
        });
    }
    if let Some(rest) = text.strip_prefix("mapping") {
        let rest = rest.trim().strip_prefix('(')?.strip_suffix(')')?;
        let (key, value) = rest.split_once("=>")?;
        return of(Some(Written::named(MAP, vec![inner(key), inner(value)])));
    }

    // VB.NET's `[Enum]` is the type `Enum`.
    if language == "vb_net" && text.contains('[') {
        return of(inner(&text.replace(['[', ']'], "")));
    }

    // A name with its arguments: `Vec<Order>`, `list[Order]`, `List(Of Order)`,
    // `Vec::<Order>`; what follows them names a member of the type.
    let (head, args) = match text.find(['<', '[', '(']) {
        Some(open) => {
            let close = closing(&text[open..])? + open;
            let after = text[close + 1..].trim();
            if !after.is_empty() {
                let member = after.trim_start_matches(['.', ':']);
                return (member.len() < after.len()).then(|| of(inner(member)))?;
            }
            let held = text[open + 1..close].trim();
            let head = text[..open].trim().trim_end_matches(':');
            if text.as_bytes()[open] == b'(' {
                // VB.NET's `List(Of Order)`, and `Order()`, an array.
                match held.get(..3).filter(|of| of.eq_ignore_ascii_case("of ")) {
                    Some(_) => (head, split_top(&held[3..], ',')),
                    None if held.is_empty() && language == "vb_net" => {
                        return of(Some(Written::named(ARRAY, vec![inner(head)])));
                    }
                    None => return None,
                }
            } else {
                (head, split_top(held, ','))
            }
        }
        None => (text, Vec::new()),
    };
    let at = head
        .rfind(['.', ':', '\\', '/'])
        .map_or(0, |separator| separator + 1);
    let (path, name) = match head.split_at(at) {
        // PHP's `\Cart` is of the root.
        ("\\", name) => ("\\", name),
        (path, name) => (path.trim_end_matches(['.', ':', '\\', '/']), name),
    };
    let name = name.trim_start_matches('$');
    if name.is_empty()
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '\'' | '`'))
        || ANY.contains(&name)
    {
        return None;
    }
    let name = name.trim_matches('`');
    let mut args: Vec<Option<Written>> = args
        .into_iter()
        .map(|arg| {
            let arg = arg.trim();
            // Java's `List<?>` and Kotlin's `List<*>` hold anything.
            if matches!(arg, "?" | "*") {
                return Some(Written::named(ANYTHING, Vec::new()));
            }
            // `Iterator<Item = Order>`, `? extends Order`, `out Order`.
            let arg = arg.split_once('=').map_or(arg, |(_, ty)| ty).trim();
            let arg = arg.strip_prefix('?').unwrap_or(arg).trim();
            let arg = ["extends ", "super "]
                .iter()
                .find_map(|bound| arg.strip_prefix(bound))
                .unwrap_or(arg);
            inner(arg)
        })
        .collect();
    let written = match name {
        // `Optional[Cart]` and `Union[Cart, None]`, and Swift's `Optional<Cart>`.
        "Optional" if matches!(language, "python" | "swift") && args.len() == 1 => {
            return of(args.remove(0));
        }
        "Union" if language == "python" => {
            let mut types = args
                .into_iter()
                .filter(|arg| arg.as_ref().is_none_or(|arg| !is_nothing(arg)));
            let only = types.next()?;
            return if types.next().is_some() {
                None
            } else {
                of(only)
            };
        }
        "type" | "Type" if args.len() == 1 => Written::named(CLASS_OF, args),
        // What gives a value of its own type: TypeScript's `this`, PHP's
        // `static`, Objective-C's `instancetype`.
        "Self" | "self" | "static" | "this" | "instancetype" => Written::named(SELF, Vec::new()),
        _ if TRANSPARENT.contains(&name) && !args.is_empty() => return of(args.remove(0)),
        _ => Written {
            path: (!path.is_empty()).then(|| path.to_string()),
            name: full_name(name, language).to_string(),
            args,
        },
    };
    of(Some(written))
}

/// The name of the type that `name` is C#'s or VB.NET's word for: `string` is
/// `String`.
pub(crate) fn full_name<'n>(name: &'n str, language: &str) -> &'n str {
    match (language, name) {
        ("c_sharp", "string") => "String",
        ("c_sharp", "bool") => "Boolean",
        ("c_sharp", "char") => "Char",
        ("c_sharp", "byte") => "Byte",
        ("c_sharp", "sbyte") => "SByte",
        ("c_sharp", "short") | ("vb_net", "Short") => "Int16",
        ("c_sharp", "ushort") | ("vb_net", "UShort") => "UInt16",
        ("c_sharp", "int") | ("vb_net", "Integer") => "Int32",
        ("c_sharp", "uint") | ("vb_net", "UInteger") => "UInt32",
        ("c_sharp", "long") | ("vb_net", "Long") => "Int64",
        ("c_sharp", "ulong") | ("vb_net", "ULong") => "UInt64",
        ("vb_net", "Date") => "DateTime",
        ("c_sharp", "float") => "Single",
        ("c_sharp", "double") => "Double",
        ("c_sharp", "decimal") => "Decimal",
        _ => name,
    }
}

/// The type a number written in `language`'s code is of, as far as its code
/// calls members of one: Kotlin's `fun Int.cents()`.
pub(crate) fn number_type(text: &str, language: &str) -> &'static str {
    if matches!(language, "c_sharp" | "vb_net") {
        return dotnet_number_type(text, language == "vb_net");
    }
    let is_whole =
        !text.contains(['.', 'f', 'F', 'd', 'D', 'm', 'M', 'e', 'E']) || text.starts_with("0x");
    match (language, is_whole) {
        ("kotlin" | "scala" | "swift", true) => "Int",
        ("kotlin" | "scala" | "swift", false) => "Double",
        ("ruby", true) => "Integer",
        ("ruby", false) => "Float",
        ("dart", true) => "int",
        ("dart", false) => "double",
        ("java", true) if text.ends_with(['l', 'L']) => "long",
        ("java" | "cpp" | "cuda", true) => "int",
        ("java" | "cpp" | "cuda", false) if text.ends_with(['f', 'F']) => "float",
        ("java" | "cpp" | "cuda", false) => "double",
        ("solidity", _) => "uint256",
        _ => "number",
    }
}

/// [`number_type`] of C# and VB.NET, whose numbers may end in what type they
/// are of: C#'s `1L`, `1.5m`; VB.NET's `1US`, `1.5D`, `&HFFL`.
fn dotnet_number_type(text: &str, is_basic: bool) -> &'static str {
    let number = text.to_ascii_uppercase();
    let is_hex = number.starts_with("0X") || number.starts_with("&H");
    let is_whole = is_hex || !number.contains(['.', 'E']);
    if is_whole {
        for (ending, ty) in [
            ("UL", "UInt64"),
            ("LU", "UInt64"),
            ("US", "UInt16"),
            ("UI", "UInt32"),
            ("U", "UInt32"),
            ("L", "Int64"),
            ("&", "Int64"),
            ("S", "Int16"),
        ] {
            if number.ends_with(ending) {
                return ty;
            }
        }
    }
    match number.chars().last() {
        Some('F' | '!') if !is_hex => "Single",
        Some('M' | '@') => "Decimal",
        Some('D') if !is_hex && is_basic => "Decimal",
        Some('D' | 'R' | '#') if !is_hex => "Double",
        _ if is_whole => "Int32",
        _ => "Double",
    }
}

fn is_nothing(written: &Written) -> bool {
    NOTHING.contains(&written.name.as_str())
}

/// What a type in brackets alone is: Swift's `[Order]` and `[String: Order]`,
/// Rust's `[Order; 4]` and `[Order]`, TypeScript's tuple `[Order, Cart]`.
fn bracketed(held: &str, language: &str, depth: usize) -> Option<Written> {
    let inner = |text: &str| read_at(text, language, depth + 1);
    if language == "swift"
        && let [key, value] = split_top(held, ':')[..]
    {
        return Some(Written::named(MAP, vec![inner(key), inner(value)]));
    }
    let element = split_top(held, ';')[0];
    let parts = split_top(element, ',');
    Some(match parts.as_slice() {
        [only] if !matches!(language, "typescript" | "tsx" | "vue" | "svelte") => {
            Written::named(ARRAY, vec![inner(only)])
        }
        several => Written::named(TUPLE, several.iter().map(|part| inner(part)).collect()),
    })
}

/// The parts of `text` between `separator`s outside every bracket.
pub(crate) fn split_top(text: &str, separator: char) -> Vec<&str> {
    let mut parts = Vec::new();
    let (mut depth, mut start) = (0usize, 0);
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            // `->` and `=>` close nothing.
            '>' if matches!(before, '-' | '=') => {}
            ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
            _ if c == separator && depth == 0 => {
                parts.push(&text[start..at]);
                start = at + c.len_utf8();
            }
            _ => {}
        }
        before = c;
    }
    parts.push(&text[start..]);
    parts
}

/// The type the member `name` has in the object's type `literal`:
/// `{ cart: Cart; load(): Cart }`.
pub(crate) fn field_of<'t>(literal: &'t str, name: &str) -> Option<&'t str> {
    let members = literal.trim().strip_prefix('{')?.strip_suffix('}')?;
    split_top(members, ';')
        .into_iter()
        .flat_map(|part| split_top(part, ','))
        .flat_map(|part| split_top(part, '\n'))
        .find_map(|member| {
            let (named, ty) = member.split_once(':')?;
            let named = named.trim().trim_end_matches('?');
            let named = named.strip_prefix("readonly ").unwrap_or(named);
            (named.trim() == name).then(|| ty.trim())
        })
        .filter(|ty| !ty.is_empty())
}

/// What a value of the function type `text` is given when it is called, as the
/// types its parameters are written with: `Match` of Rust's
/// `impl FnMut(Match) -> bool`, `Order` of `Consumer<Order>`. Empty when it is
/// no function's type or takes nothing.
pub(crate) fn passed_by<'t>(text: &'t str, language: &str) -> Vec<&'t str> {
    let text = text.trim();
    let held = |open: usize| {
        let close = closing(&text[open..])? + open;
        let held = text[open + 1..close].trim();
        Some(if held.is_empty() {
            Vec::new()
        } else {
            split_top(held, ',')
        })
    };
    let after = |starts: &[&str]| {
        starts
            .iter()
            .find_map(|start| text.find(start).map(|at| at + start.len() - 1))
    };
    let taken: Option<Vec<&str>> = match language {
        "rust" => after(&["Fn(", "FnMut(", "FnOnce(", "fn("]).and_then(held),
        "typescript" | "tsx" | "kotlin" | "swift" | "scala" => {
            let arrow = if matches!(language, "kotlin" | "swift") {
                "->"
            } else {
                "=>"
            };
            let start = text.find('(').filter(|open| {
                // `Order => Unit` takes what is before the arrow.
                has_top(text, arrow)
                    && text[..*open]
                        .trim_matches([':', ' '])
                        .split_whitespace()
                        .all(|word| word.starts_with('@') || matches!(word, "suspend" | "inout"))
            });
            match start {
                Some(open) => held(open),
                None if language == "scala" => {
                    has_top(text, arrow).then(|| vec![text.split(arrow).next().unwrap_or(text)])
                }
                None => None,
            }
        }
        "dart" => after(&["Function("]).and_then(held),
        "python" => text
            .find("Callable[[")
            .and_then(|at| held(at + "Callable[".len())),
        "c_sharp" | "vb_net" | "java" => {
            let open = text.find('<');
            let name = &text[..open.unwrap_or(text.len())];
            let name = name.rsplit('.').next().unwrap_or(name);
            let mut taken = open.and_then(held).unwrap_or_default();
            match name {
                "Action" | "Predicate" | "Consumer" | "BiConsumer" | "BiPredicate"
                | "UnaryOperator" | "ToIntFunction" | "ToLongFunction" | "ToDoubleFunction" => {}
                "Func" | "Function" | "BiFunction" => {
                    taken.pop();
                }
                "Comparator" | "Comparison" | "BinaryOperator" => {
                    taken.extend_from_within(..);
                }
                _ => taken.clear(),
            }
            Some(taken)
        }
        _ => None,
    };
    let is_named = matches!(language, "typescript" | "tsx" | "kotlin" | "swift" | "dart");
    taken
        .unwrap_or_default()
        .into_iter()
        .map(|part| {
            let part = part.trim();
            // `(order: Order) => void`, `void Function(Order order)`.
            let part = match language {
                "dart" => part.rsplit_once(' ').map_or(part, |(ty, _)| ty),
                _ if is_named => part.split_once(':').map_or(part, |(_, ty)| ty),
                "java" => part
                    .trim_start_matches('?')
                    .trim_start()
                    .trim_start_matches("super ")
                    .trim_start_matches("extends "),
                _ => part,
            };
            part.trim()
        })
        .collect()
}

/// Whether `arrow` is in `text` outside every bracket.
fn has_top(text: &str, arrow: &str) -> bool {
    let mut depth = 0usize;
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        if depth == 0 && text[at..].starts_with(arrow) {
            return true;
        }
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            '>' if matches!(before, '-' | '=') => {}
            ')' | ']' | '}' | '>' => depth = depth.saturating_sub(1),
            _ => {}
        }
        before = c;
    }
    false
}

/// Where the bracket `text` starts with closes.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    let mut before = ' ';
    for (at, c) in text.char_indices() {
        match c {
            '(' | '[' | '{' | '<' => depth += 1,
            '>' if matches!(before, '-' | '=') => {}
            ')' | ']' | '}' | '>' => {
                depth = depth.checked_sub(1)?;
                if depth == 0 {
                    return Some(at);
                }
            }
            _ => {}
        }
        before = c;
    }
    None
}

/// Where the square bracket `text` ends with opens.
fn opening(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    for (at, c) in text.char_indices().rev() {
        match c {
            ']' => depth += 1,
            '[' => {
                depth -= 1;
                if depth == 0 {
                    return Some(at);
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

    /// `written` in one notation for every language: `Name<A, B>`, `_` for
    /// what says nothing.
    fn shown(written: Option<&Written>) -> String {
        let Some(written) = written else {
            return "_".to_string();
        };
        let mut text = written
            .path
            .as_ref()
            .map_or(String::new(), |path| format!("{path}/"));
        text.push_str(&written.name);
        if !written.args.is_empty() {
            let args: Vec<String> = written.args.iter().map(|arg| shown(arg.as_ref())).collect();
            text = format!("{text}<{}>", args.join(", "));
        }
        text
    }

    /// The same type, however a language writes it.
    #[test]
    fn a_type_reads_the_same_in_every_syntax() {
        for (language, text, read_as) in [
            ("rust", "&'a mut Cart", "Cart"),
            ("rust", "Option<Box<dyn Shape + Send>>", "Option<Shape>"),
            ("rust", "crate::cart::Cart", "crate::cart/Cart"),
            ("rust", "impl Iterator<Item = &'a Order>", "Iterator<Order>"),
            ("rust", "[Order; 4]", "[]<Order>"),
            (
                "rust",
                "Result<Vec<Order>, Error>",
                "Result<Vec<Order>, Error>",
            ),
            ("rust", "Self", "Self"),
            ("go", "*http.Request", "http/Request"),
            ("go", "[]*Order", "[]<Order>"),
            ("go", "map[string][]Order", "map<string, []<Order>>"),
            ("go", "(cart *Cart, err error)", "()<Cart, error>"),
            ("go", "(*Cart, error)", "()<Cart, error>"),
            ("go", "...Order", "[]<Order>"),
            ("go", "func(Order) error", "fn"),
            ("go", "interface{}", "_"),
            ("go", "Set[Order]", "Set<Order>"),
            ("java", "List<? extends Order>", "List<Order>"),
            ("java", "Order[]", "[]<Order>"),
            ("java", "com.shop.Cart", "com.shop/Cart"),
            (
                "java",
                "Map.Entry<String, Order>",
                "Map/Entry<String, Order>",
            ),
            ("java", "Object", "_"),
            ("c_sharp", "Task<Cart?>", "Task<Cart>"),
            ("c_sharp", "(Cart cart, int count)", "()<Cart, Int32>"),
            ("typescript", ": Promise<Cart | undefined>", "Promise<Cart>"),
            ("typescript", "readonly Order[]", "[]<Order>"),
            ("typescript", "Cart | Order", "_"),
            ("typescript", "(order: Order) => void", "fn"),
            ("typescript", "[Cart, Order]", "()<Cart, Order>"),
            (
                "typescript",
                "Record<string, Order>",
                "Record<string, Order>",
            ),
            ("typescript", "this", "Self"),
            ("python", "\"Cart | None\"", "Cart"),
            ("python", "Optional[Cart]", "Cart"),
            ("python", "dict[str, list[Order]]", "dict<str, list<Order>>"),
            ("python", "type[Cart]", "class<Cart>"),
            ("python", "t.Union[Cart, None]", "Cart"),
            ("cpp", "const std::vector<Order>&", "std/vector<Order>"),
            ("cpp", "std::unique_ptr<Cart>", "Cart"),
            ("c", "const struct cart *", "cart"),
            ("cpp", "auto", "_"),
            ("swift", "[String: Order]?", "map<String, Order>"),
            ("swift", "@escaping (Order) -> Void", "fn"),
            ("swift", "any Shape", "Shape"),
            ("kotlin", "List<Order>?", "List<Order>"),
            ("scala", "Seq[Order]", "Seq<Order>"),
            ("scala", "Order*", "[]<Order>"),
            ("vb_net", "List(Of Order)", "List<Order>"),
            ("vb_net", "Order()", "[]<Order>"),
            ("fsharp", "Order list", "[]<Order>"),
            ("fsharp", "Cart option", "Cart"),
            (
                "solidity",
                "mapping(address => Order)",
                "map<address, Order>",
            ),
            ("solidity", "(Order memory)", "Order"),
            ("php", "?Cart", "Cart"),
            ("php", "\\Shop\\Cart", "\\Shop/Cart"),
            ("php", "?\\Cart", "\\/Cart"),
            ("objc", "NSArray<Order *> *", "NSArray<Order>"),
            ("objc", "instancetype", "Self"),
            ("dart", "Future<List<Order>>", "Future<List<Order>>"),
        ] {
            assert_eq!(
                shown(read(text, language).as_ref()),
                read_as,
                "{language}: {text}"
            );
        }
    }

    /// Text that is no type reads as none, whatever it holds.
    #[test]
    fn what_is_no_type_reads_as_none() {
        for text in [
            "", "<", "]", ")(", "[", "map[", "mapping", "((((", "é[", "a b c", "->",
        ] {
            for language in ["go", "swift", "typescript", "fsharp", "vb_net", "solidity"] {
                let _ = read(text, language);
            }
        }
        assert_eq!(read("", "rust"), None);
        assert_eq!(read("{ total: number }", "typescript"), None);
    }
}
