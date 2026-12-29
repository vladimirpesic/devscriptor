//! How many arguments a function takes and how many a call gives it, which
//! tell overloads and same-named methods apart: `cart.add(item, 2)` is no call
//! of `add(Order order)`.

use tree_sitter::Node;

use super::typing::written::split_top;

/// How many arguments a function takes: at least `.0`, at most `.1`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arity(pub u8, pub u8);

/// The modifier of a function that is called as a member of its first
/// parameter, where an attribute says so.
pub(crate) const EXTENSION: &str = "extension";

/// The most arguments that are counted; as many as this may be any number.
const MANY: u8 = u8::MAX;

impl Arity {
    /// Whether a call with `arguments` can be of the function.
    #[must_use]
    pub const fn takes(self, arguments: u8) -> bool {
        self.0 <= arguments && arguments <= self.1
    }

    /// [`Self::of`], for a function with `modifiers`: one that overrides
    /// another in Kotlin or Scala has the defaults of that one's parameters,
    /// which it does not write; VB.NET's extension method is called on its
    /// first.
    #[must_use]
    pub fn of_declared(list: &str, language: &str, modifiers: Option<&str>) -> Option<Self> {
        let arity = Self::of(list, language)?;
        let has = |modifier: &str| {
            modifiers.is_some_and(|text| text.split([',', ' ']).any(|word| word == modifier))
        };
        Some(match language {
            "kotlin" | "scala" if has("override") => Self(0, arity.1),
            "vb_net" if has(EXTENSION) => Self(arity.0.saturating_sub(1), arity.1),
            _ => arity,
        })
    }

    /// The arity of a function of `language` with the parameters `list`, as
    /// written; `None` in a language whose calls may leave out or add
    /// arguments as they like.
    #[must_use]
    pub fn of(list: &str, language: &str) -> Option<Self> {
        if !counts_arguments(language) {
            return None;
        }
        let list = list.trim();
        let list = list
            .strip_prefix('(')
            .and_then(|list| list.strip_suffix(')'))
            .unwrap_or(list);
        let (mut least, mut most) = (0u8, 0u8);
        // Dart's `{named}` and `[optional]` ones, from the bracket on.
        let (list, optional) = match (language, list.find(['{', '['])) {
            ("dart", Some(open)) => {
                let (list, rest) = list.split_at(open);
                (list, rest.trim_matches(['{', '}', '[', ']', ' ', '\n']))
            }
            _ => (list, ""),
        };
        for parameter in split_top(optional, ',') {
            if !parameter.trim().is_empty() {
                most = most.saturating_add(1);
                let is_required = parameter.trim_start().starts_with("required ");
                least = least.saturating_add(u8::from(is_required));
            }
        }
        for parameter in split_top(list, ',') {
            let parameter = parameter.trim();
            if parameter.is_empty() || is_receiver(parameter, language) {
                continue;
            }
            // Python's `/` and `*`, between parameters of other kinds.
            if language == "python" && matches!(parameter, "/" | "*") {
                continue;
            }
            // C#'s extension method is called on the first.
            if language == "c_sharp" && parameter.starts_with("this ") {
                most = most.saturating_add(1);
                continue;
            }
            // Several of one type in Go: `(a, b int)` is two already.
            let variadic = parameter.contains("...")
                || (language == "c_sharp" && parameter.contains("params "))
                || (language == "vb_net" && parameter.contains("ParamArray "))
                || (language == "kotlin" && parameter.contains("vararg "))
                || (language == "scala" && parameter.ends_with('*'))
                || (matches!(language, "python" | "ruby") && parameter.starts_with('*'));
            if variadic {
                most = MANY;
                continue;
            }
            let optional = has_default(parameter)
                || (language == "ruby" && (parameter.starts_with('&') || parameter.contains(": ")))
                || (language == "vb_net" && parameter.starts_with("Optional "))
                // TypeScript's `total?: number`; C#'s `int? total` is given.
                || (matches!(language, "typescript" | "tsx")
                    && parameter
                        .split([':', ' '])
                        .next()
                        .is_some_and(|name| name.ends_with('?')));
            most = most.saturating_add(1);
            least = least.saturating_add(u8::from(!optional));
        }
        Some(Self(least, most))
    }
}

/// Whether calls in `language` give a function the arguments it declares, no
/// fewer and no more.
fn counts_arguments(language: &str) -> bool {
    matches!(
        language,
        "rust"
            | "go"
            | "java"
            | "kotlin"
            | "scala"
            | "c_sharp"
            | "vb_net"
            | "swift"
            | "dart"
            | "cpp"
            | "cuda"
            | "python"
            | "ruby"
            | "php"
            | "solidity"
            | "typescript"
            | "tsx"
    )
}

/// Whether `parameter` is what the function is called on, or C's `void`.
fn is_receiver(parameter: &str, language: &str) -> bool {
    let name = parameter
        .split(':')
        .next()
        .unwrap_or_default()
        .trim_start_matches(['&', '\''])
        .trim();
    match language {
        "rust" => name == "self" || name.ends_with(" self"),
        "python" => matches!(name, "self" | "cls" | "mcs"),
        "typescript" | "tsx" => name == "this",
        "cpp" | "cuda" => name == "void",
        _ => false,
    }
}

/// Whether `parameter` has a default: an `=` that is no part of a type
/// (`Iterator<Item = u8>`) or of an operator.
fn has_default(parameter: &str) -> bool {
    let mut depth = 0usize;
    let bytes = parameter.as_bytes();
    bytes.iter().enumerate().any(|(at, byte)| {
        match byte {
            b'(' | b'[' | b'{' | b'<' => depth += 1,
            b')' | b']' | b'}' => depth = depth.saturating_sub(1),
            b'>' if at > 0 && !matches!(bytes[at - 1], b'-' | b'=') => {
                depth = depth.saturating_sub(1);
            }
            _ => {}
        }
        *byte == b'=' && depth == 0 && bytes.get(at + 1) != Some(&b'>')
    })
}

/// The arguments of the call `node`, in its parentheses.
fn argument_list(node: Node) -> Option<Node> {
    let is_list = |node: &Node| {
        matches!(
            node.kind(),
            "arguments"
                | "argument_list"
                | "value_arguments"
                | "call_arguments"
                | "invocation_arguments"
        )
    };
    let mut cursor = node.walk();
    let children: Vec<Node> = node.named_children(&mut cursor).collect();
    node.child_by_field_name("arguments")
        .filter(is_list)
        .or_else(|| children.iter().copied().find(is_list))
        .or_else(|| {
            // Swift's and Dart's are in what follows the callee.
            children.iter().rev().find_map(|child| {
                let mut cursor = child.walk();
                child
                    .kind()
                    .contains("suffix")
                    .then(|| child.named_children(&mut cursor).find(is_list))?
            })
        })
}

/// The nodes of the arguments the call `node` gives in its parentheses.
pub(crate) fn argument_nodes(node: Node) -> Vec<Node> {
    fn children<'t>(node: Node<'t>, kind: &str) -> Vec<Node<'t>> {
        let mut cursor = node.walk();
        node.named_children(&mut cursor)
            .filter(|child| child.kind() == kind)
            .collect()
    }
    if let Some(list) = argument_list(node) {
        let mut cursor = list.walk();
        return list
            .named_children(&mut cursor)
            .filter(|argument| !argument.kind().contains("comment"))
            .collect();
    }
    // Solidity's are the call's own children; `f({order: cart, count: 1})`
    // names each.
    let given = children(node, "call_argument");
    match given.as_slice() {
        [only] => {
            let named = children(*only, "call_struct_argument");
            if named.is_empty() { given } else { named }
        }
        _ => given,
    }
}

/// Whether the call `node` gives a function after its parentheses: Kotlin's
/// and Swift's `each { … }`.
pub(crate) fn is_trailing_function(node: Node, language: &str) -> bool {
    let is_lambda = |node: &Node| {
        matches!(
            node.kind(),
            "annotated_lambda" | "lambda_literal" | "block" | "do_block"
        )
    };
    let mut cursor = node.walk();
    matches!(language, "kotlin" | "swift")
        && node.named_children(&mut cursor).any(|child| {
            let mut cursor = child.walk();
            is_lambda(&child)
                || child.kind() == "call_suffix"
                    && child.named_children(&mut cursor).any(|c| is_lambda(&c))
        })
}

/// How many arguments the call `node` of `language` gives; `None` when its
/// syntax does not tell, or one stands for several (`*args`).
pub(crate) fn arguments_of(node: Node, content: &str, language: &str) -> Option<u8> {
    if !counts_arguments(language) {
        return None;
    }
    let trailing = is_trailing_function(node, language);
    if argument_list(node).is_none() && language != "solidity" {
        return trailing.then_some(1);
    }
    let mut count = u8::from(trailing);
    for argument in argument_nodes(node) {
        let kind = argument.kind();
        let text = content.get(argument.start_byte()..argument.end_byte())?;
        if text.starts_with(['*', '.']) || text.ends_with("...") || kind.contains("splat") {
            // `*args`, `...items`, `items...`; Rust's `*cart` is one.
            if !(matches!(
                language,
                "rust" | "go" | "c_sharp" | "cpp" | "cuda" | "swift"
            ) && !text.ends_with("...")
                && !text.starts_with("..."))
            {
                return None;
            }
        }
        // Ruby's `&:total` and `&block`, its block.
        if language == "ruby" && kind == "block_argument" {
            continue;
        }
        count = count.saturating_add(1);
    }
    Some(count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_function_takes_the_parameters_it_declares() {
        for (list, language, least, most) in [
            ("()", "java", 0, 0),
            ("(Order order, int count)", "java", 2, 2),
            ("(String... names)", "java", 0, MANY),
            ("(&mut self, items: Vec<(u8, u8)>)", "rust", 1, 1),
            ("(self: Arc<Self>, f: impl Fn(u8) -> u8)", "rust", 1, 1),
            ("(items: impl Iterator<Item = u8>)", "rust", 1, 1),
            ("(self, items, *, limit=10, **rest)", "python", 1, MANY),
            ("(cls, /, name: str = \"a\")", "python", 0, 1),
            ("(this Cart cart, decimal rate)", "c_sharp", 1, 2),
            ("(string format, params object[] args)", "c_sharp", 1, MANY),
            ("(string text = null)", "c_sharp", 0, 1),
            ("(string? text, int? count = 1)", "c_sharp", 1, 2),
            ("(String? text, [int? count])", "dart", 1, 2),
            ("(val items: List<Order>, limit: Int = 3)", "kotlin", 1, 2),
            (
                "(String name, {required int size, bool open = true})",
                "dart",
                2,
                3,
            ),
            (
                "(MediaType header, [Encoding fallback = latin1])",
                "dart",
                1,
                2,
            ),
            ("(label, color = 1, &block)", "ruby", 1, 3),
            ("(site:, limit: 3)", "ruby", 1, 2),
            ("(void)", "cpp", 0, 0),
            ("(const std::map<int, int>& items, int n = 0)", "cpp", 1, 2),
            ("(this: Cart, total?: number, rate = 1)", "typescript", 0, 2),
            ("(orders ...Order)", "go", 0, MANY),
        ] {
            assert_eq!(
                Arity::of(list, language),
                Some(Arity(least, most)),
                "{language} {list}"
            );
        }
        assert_eq!(Arity::of("(a, b)", "javascript"), None);
        assert!(Arity(1, 2).takes(2) && !Arity(1, 2).takes(0) && !Arity(1, 2).takes(3));
    }
}
