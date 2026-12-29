//! What a call gives and a function takes, beyond how many: `out.value(name)`
//! with a `String name` calls `value(String value)`, not `value(long value)`.
//!
//! A file records what each of a call's arguments is ([`Argument`]), as it
//! does a receiver, in the languages where functions of one name differ in what
//! they take ([`has_overloads`]); [`crate::graph::overloads`] compares that
//! with the parameters ([`parameters_of`]) once every file is known.

use tree_sitter::Node;

use super::arity::{EXTENSION, argument_nodes, is_trailing_function};
use super::typing::Chain;
use super::typing::written::split_top;
use crate::entities::Function;

/// Between a stored call's arguments.
const ARGUMENT_END: char = '\u{1e}';

/// Between a stored argument's label and its value.
const LABEL_END: char = '\u{1f}';

/// Whether functions of one name may differ in no more than what they take.
pub(crate) fn has_overloads(language: &str) -> bool {
    matches!(
        language,
        "java" | "kotlin" | "scala" | "c_sharp" | "vb_net" | "swift" | "cpp" | "cuda" | "solidity"
    )
}

/// What a call gives for one parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Argument {
    /// The parameter it names: `order` of Swift's `add(order: found)`.
    pub(crate) label: Option<String>,
    /// The steps to its value, when the file tells.
    pub(crate) value: Option<Chain>,
}

impl Argument {
    /// A call's arguments as stored; `None` when nothing is told of any.
    pub(crate) fn encode(arguments: &[Self]) -> Option<String> {
        if arguments
            .iter()
            .all(|argument| argument.label.is_none() && argument.value.is_none())
        {
            return None;
        }
        let parts: Vec<String> = arguments
            .iter()
            .map(|argument| {
                let value = argument.value.as_ref().map(Chain::encode);
                match &argument.label {
                    Some(label) => format!("{label}{LABEL_END}{}", value.unwrap_or_default()),
                    None => value.unwrap_or_default(),
                }
            })
            .collect();
        Some(parts.join(&ARGUMENT_END.to_string()))
    }

    /// The arguments [`Self::encode`] stored: each one's label, and its value
    /// as stored.
    pub(crate) fn decode(stored: &str) -> Vec<(Option<&str>, Option<&str>)> {
        stored
            .split(ARGUMENT_END)
            .map(|part| {
                let (label, value) = match part.split_once(LABEL_END) {
                    Some((label, value)) => (Some(label), value),
                    None => (None, part),
                };
                (label, (!value.is_empty()).then_some(value))
            })
            .collect()
    }
}

/// The arguments the call `node` gives, with what `value` tells of each.
pub(crate) fn arguments_given<'t>(
    node: Node<'t>,
    content: &str,
    language: &str,
    value: impl Fn(Node<'t>) -> Option<Chain>,
) -> Vec<Argument> {
    let label_end = match language {
        "kotlin" | "scala" => "=",
        "c_sharp" | "swift" | "solidity" => ":",
        "vb_net" => ":=",
        _ => "",
    };
    let mut given: Vec<Argument> = argument_nodes(node)
        .into_iter()
        .map(|argument| {
            let text = content
                .get(argument.start_byte()..argument.end_byte())
                .unwrap_or_default();
            let label = text
                .find(|c: char| !(c.is_alphanumeric() || c == '_'))
                .filter(|&end| end > 0 && !label_end.is_empty())
                .and_then(|end| {
                    let rest = text[end..].trim_start().strip_prefix(label_end)?;
                    (!rest.starts_with(['=', ':'])).then(|| text[..end].to_string())
                });
            let is_wrapped = argument.kind().ends_with("argument");
            let held = if is_wrapped || label.is_some() {
                u32::try_from(argument.named_child_count())
                    .ok()
                    .and_then(|count| argument.named_child(count.checked_sub(1)?))
            } else {
                Some(argument)
            };
            let value = match text.rsplit([' ', ':', '=']).next() {
                Some("true" | "false" | "True" | "False") => Chain::typed("Boolean"),
                _ => held.and_then(&value),
            };
            Argument { label, value }
        })
        .collect();
    if is_trailing_function(node, language) {
        given.push(Argument {
            label: None,
            value: Chain::typed("fn()"),
        });
    }
    given
}

/// A parameter as a function declares it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Parameter<'a> {
    /// What a call names it by; `None` for Swift's `_`.
    pub(crate) label: Option<&'a str>,
    /// Its type, as written.
    pub(crate) ty: &'a str,
    /// Whether a call may leave it out.
    pub(crate) is_optional: bool,
    /// Whether it takes any number of arguments.
    pub(crate) is_variadic: bool,
    /// Whether it is what an extension method is called on, where its own text
    /// says so: C#'s `this Cart cart`.
    pub(crate) is_receiver: bool,
}

/// The type that `function` is called on as a member, as C#'s and VB.NET's
/// extension methods are: that of its first parameter.
pub(crate) fn extends(function: &Function) -> Option<&str> {
    let is_marked = || {
        let modifiers = function.modifiers.as_deref().unwrap_or_default();
        modifiers.split(", ").any(|modifier| modifier == EXTENSION)
    };
    let first = parameters_of(function.parameters.as_deref()?, &function.language)
        .into_iter()
        .next()?;
    let is_extension = first.is_receiver || (function.language == "vb_net" && is_marked());
    is_extension.then_some(first.ty)
}

/// The parameters in the list a function of `language` declares.
pub(crate) fn parameters_of<'a>(list: &'a str, language: &str) -> Vec<Parameter<'a>> {
    let list = list.trim();
    let list = list
        .strip_prefix('(')
        .and_then(|list| list.strip_suffix(')'))
        .unwrap_or(list);
    split_top(list, ',')
        .into_iter()
        .map(str::trim)
        .filter(|parameter| !parameter.is_empty() && *parameter != "void")
        .filter_map(|parameter| read_parameter(parameter, language))
        .collect()
}

/// Words before a parameter that say how it is passed, not what it is.
const MODIFIERS: &[&str] = &[
    "final",
    "this",
    "ref",
    "out",
    "in",
    "params",
    "scoped",
    "vararg",
    "noinline",
    "crossinline",
    "val",
    "var",
    "implicit",
    "using",
    "private",
    "protected",
    "override",
    "inout",
    "ByVal",
    "ByRef",
    "ParamArray",
    "Optional",
];

fn read_parameter<'a>(parameter: &'a str, language: &str) -> Option<Parameter<'a>> {
    let (mut text, default) = match default_at(parameter) {
        Some(at) => (parameter[..at].trim(), true),
        None => (parameter, false),
    };
    let (mut is_optional, mut is_variadic, mut is_receiver) = (default, false, false);
    loop {
        // VB.NET's `<Out> total As Integer`, `[String] As String`.
        if language == "vb_net" && text.starts_with('<') {
            text = text.split_once('>')?.1.trim_start();
            continue;
        }
        // `@NonNull`, `@Named("cart")`, `[FromBody]`.
        if text.starts_with(['@', '[']) && language != "vb_net" {
            let end = match text.find(|c: char| !(c.is_alphanumeric() || "@_.".contains(c))) {
                Some(open) if text[open..].starts_with(['(', '[']) => {
                    open + closing(&text[open..])? + 1
                }
                Some(end) if text.starts_with('@') => end,
                _ => return None,
            };
            text = text.get(end..)?.trim_start();
            continue;
        }
        let Some((word, rest)) = text.split_once(char::is_whitespace) else {
            break;
        };
        if !MODIFIERS.contains(&word) {
            break;
        }
        is_variadic |= matches!(word, "params" | "vararg" | "ParamArray");
        is_optional |= word == "Optional";
        is_receiver |= word == "this" && language == "c_sharp";
        text = rest.trim_start();
    }
    let (label, mut ty) = match language {
        "kotlin" | "scala" | "swift" => {
            let (names, ty) = text.split_once(':')?;
            // Swift's `_ order: Order` and `for order: Order`.
            let label = names.split_whitespace().next()?;
            (
                (label != "_" || language != "swift").then_some(label),
                ty.trim(),
            )
        }
        "vb_net" => {
            let (name, ty) = text.split_once(" As ")?;
            let name = name.trim_end_matches("()").trim();
            (Some(name.trim_matches(['[', ']'])), ty.trim())
        }
        _ => {
            // `const Order& order`, `Order... orders`, `int`, `Order *`.
            let start = text
                .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
                .map_or(0, |at| at + 1);
            let (before, name) = (text[..start].trim_end(), &text[start..]);
            let is_type_alone = before.is_empty()
                || name.is_empty()
                || matches!(before, "const" | "unsigned" | "signed" | "struct" | "class")
                || before.ends_with("::");
            if is_type_alone {
                (None, text)
            } else {
                (Some(name), before)
            }
        }
    };
    for end in ["...", "*"] {
        if (end == "..." || language == "scala")
            && let Some(of) = ty.strip_suffix(end)
        {
            ty = of.trim_end();
            is_variadic = true;
        }
    }
    (!ty.is_empty()).then_some(Parameter {
        label,
        ty,
        is_optional: is_optional || is_variadic,
        is_variadic,
        is_receiver,
    })
}

/// Where the default of `parameter` starts: an `=` outside every bracket.
fn default_at(parameter: &str) -> Option<usize> {
    let head = split_top(parameter, '=').first()?.len();
    (head < parameter.len() && !parameter[head..].starts_with("=>")).then_some(head)
}

/// Where the bracket that `text` starts with ends.
fn closing(text: &str) -> Option<usize> {
    let mut depth = 0usize;
    text.char_indices().find_map(|(at, c)| {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(at)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn read(list: &str, language: &str) -> Vec<(Option<String>, String, bool)> {
        parameters_of(list, language)
            .into_iter()
            .map(|parameter| {
                (
                    parameter.label.map(str::to_string),
                    parameter.ty.to_string(),
                    parameter.is_optional,
                )
            })
            .collect()
    }

    #[test]
    fn a_parameter_is_read_as_its_language_writes_it() {
        for (parameter, language, label, ty, is_optional) in [
            ("final Order order", "java", Some("order"), "Order", false),
            (
                "@Named(\"a, b\") List<Order> orders",
                "java",
                Some("orders"),
                "List<Order>",
                false,
            ),
            ("Order... orders", "java", Some("orders"), "Order", true),
            ("this Cart cart", "c_sharp", Some("cart"), "Cart", false),
            (
                "[FromBody] string name = \"a\"",
                "c_sharp",
                Some("name"),
                "string",
                true,
            ),
            (
                "params int[] sizes",
                "c_sharp",
                Some("sizes"),
                "int[]",
                true,
            ),
            (
                "const std::string& name",
                "cpp",
                Some("name"),
                "const std::string&",
                false,
            ),
            ("const char*", "cpp", None, "const char*", false),
            ("unsigned int", "cpp", None, "unsigned int", false),
            (
                "vararg names: String",
                "kotlin",
                Some("names"),
                "String",
                true,
            ),
            ("val limit: Int = 3", "kotlin", Some("limit"), "Int", true),
            ("orders: Order*", "scala", Some("orders"), "Order", true),
            ("_ order: Order", "swift", None, "Order", false),
            ("for order: Order", "swift", Some("for"), "Order", false),
            (
                "ByVal order As Order",
                "vb_net",
                Some("order"),
                "Order",
                false,
            ),
            (
                "uint256 amount",
                "solidity",
                Some("amount"),
                "uint256",
                false,
            ),
        ] {
            assert_eq!(
                read(parameter, language),
                [(label.map(str::to_string), ty.to_string(), is_optional)],
                "{language} {parameter}"
            );
        }
        assert_eq!(read("(int a, Map<K, V> b)", "java").len(), 2);
        assert!(read("(void)", "cpp").is_empty());
    }

    #[test]
    fn arguments_are_stored_with_what_is_told_of_them() {
        let arguments = [
            Argument {
                label: Some("order".to_string()),
                value: Chain::typed("Order"),
            },
            Argument {
                label: None,
                value: None,
            },
        ];
        let stored = Argument::encode(&arguments).unwrap();
        assert_eq!(
            Argument::decode(&stored),
            [(Some("order"), Some(":Order")), (None, None)]
        );
        assert_eq!(Argument::encode(&arguments[1..]), None);
    }
}
