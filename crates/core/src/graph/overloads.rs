//! Which of several functions of one name a call is of, by what it gives:
//! `out.value(name)` with a `String name` is a call of `value(String value)`,
//! not of `value(long value)`.
//!
//! What a call's arguments are is followed like a receiver
//! ([`super::typing`]), and so are the parameters of each function. One that
//! cannot take what is given is none the call is of; of the others, one that
//! takes each argument more closely than the rest is. What is not told
//! decides nothing, and leaves the call one of several.

use std::cmp::Ordering;

use super::typing::{Receiver, Type};
use crate::parser::overloads::{Argument, Parameter, parameters_of};
use crate::parser::symbol_table::SymbolEntry;
use crate::parser::typing::written::{ARRAY, FUNCTION, MAP, TUPLE};

/// How closely a parameter takes an argument: 0 when it is of its type.
type Closeness = u8;

/// The parameter takes anything: an `Object`, a type parameter's `T`.
const ANYTHING: Closeness = 40;

/// The files tell that neither the argument's type nor the parameter's rules
/// the other out, and no more.
const PERHAPS: Closeness = 50;

/// The files do not tell what the argument is.
const UNTOLD: Closeness = 60;

/// What a type of a language's own holds, whatever the language calls it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Plain {
    Text,
    Truth,
    Character,
    /// A whole number, by how many bytes it has.
    Whole(u8),
    /// Any other number.
    Real(u8),
}

fn plain(name: &str) -> Option<Plain> {
    Some(match name {
        "String" | "string" | "str" | "string_view" | "wstring" | "NSString" | "Substring" => {
            Plain::Text
        }
        "Boolean" | "boolean" | "bool" | "Bool" => Plain::Truth,
        "char" | "Char" | "Character" | "wchar_t" | "char16_t" | "char32_t" => Plain::Character,
        "byte" | "Byte" | "sbyte" | "SByte" | "Int8" | "UInt8" | "int8_t" | "uint8_t" => {
            Plain::Whole(1)
        }
        "short" | "Short" | "ushort" | "Int16" | "UInt16" | "int16_t" | "uint16_t" => {
            Plain::Whole(2)
        }
        "int" | "Int" | "Integer" | "uint" | "Int32" | "UInt32" | "int32_t" | "uint32_t"
        | "unsigned" | "unsigned int" | "UInt" => Plain::Whole(4),
        "long" | "Long" | "ulong" | "Int64" | "UInt64" | "int64_t" | "uint64_t" | "size_t"
        | "ptrdiff_t" | "unsigned long" | "long long" => Plain::Whole(8),
        "uint128" | "int128" => Plain::Whole(16),
        "uint256" | "int256" => Plain::Whole(32),
        "float" | "Float" | "Single" => Plain::Real(4),
        "double" | "Double" | "CGFloat" | "long double" => Plain::Real(8),
        "decimal" | "Decimal" => Plain::Real(16),
        _ => return None,
    })
}

/// Whether `language` makes a value of a type of the project's from one of
/// another type unasked: C++'s constructors, Scala's implicit conversions.
fn converts(language: &str) -> bool {
    matches!(language, "cpp" | "cuda" | "scala")
}

/// Whether a number in `language` goes where another kind of number is
/// taken, though it may lose something: C++'s, and Swift's literals.
fn narrows_numbers(language: &str) -> bool {
    matches!(language, "cpp" | "cuda" | "swift" | "solidity")
}

/// How closely a parameter of the plain type `takes` takes a value of the
/// plain type `is`; `None` when it does not.
fn plain_closeness(is: Plain, takes: Plain, language: &str) -> Option<Closeness> {
    let widened = |from: u8, to: u8| match to.cmp(&from) {
        Ordering::Equal => Some(1),
        Ordering::Greater => Some(1 + u8::try_from((to / from.max(1)).ilog2()).unwrap_or(1)),
        Ordering::Less => narrows_numbers(language).then_some(10),
    };
    match (is, takes) {
        (Plain::Whole(is), Plain::Whole(takes)) | (Plain::Real(is), Plain::Real(takes)) => {
            widened(is, takes)
        }
        (Plain::Whole(_), Plain::Real(size)) => (language != "kotlin").then_some(6 + size / 4),
        (Plain::Real(_), Plain::Whole(_)) => narrows_numbers(language).then_some(12),
        (Plain::Character, Plain::Whole(size)) => {
            matches!(language, "java" | "c_sharp" | "cpp" | "cuda" | "scala")
                .then_some(4 + size / 4)
        }
        // Of one kind under two names: Java's `int` and `Integer`.
        (is, takes) => (is == takes).then_some(1),
    }
}

/// Types every value of a type of the project's may be of without its file
/// saying so.
const IMPLIED: &[&str] = &[
    "Comparable",
    "Enum",
    "IComparable",
    "Record",
    "Serializable",
    "ValueType",
];

/// How closely the parameter `takes`, of a function in `language`, takes the
/// argument `is`; `None` when it cannot.
fn closeness(is: &Receiver, takes: &Receiver, language: &str) -> Option<Closeness> {
    let takes = match takes {
        Receiver::Of(types) => &types[0],
        _ if !matches!(is, Receiver::Of(_)) => return Some(UNTOLD),
        _ => return Some(ANYTHING),
    };
    let types = match is {
        Receiver::Of(types) => types,
        // Of no type of the project's.
        Receiver::Outside if takes.home.is_some() && !converts(language) => return None,
        _ => return Some(UNTOLD),
    };
    let is = &types[0];
    if let Some(steps) = types
        .iter()
        .position(|ty| ty.name == takes.name && ty.home == takes.home)
    {
        return Some(u8::try_from(steps).map_or(20, |steps| steps.min(20)));
    }
    if types.iter().any(|ty| ty.is_lost) || takes.is_lost {
        return Some(PERHAPS);
    }
    let converted = || converts(language).then_some(PERHAPS);
    let is_built_in = |ty: &Type| matches!(ty.name.as_str(), ARRAY | MAP | TUPLE);
    match (plain(&is.name), plain(&takes.name)) {
        (Some(is), Some(takes)) if is_outside(types) => {
            return plain_closeness(is, takes, language);
        }
        (Some(_), None) if takes.home.is_none() && is_outside(types) => {
            return may_be(takes, language).then_some(30);
        }
        (None, Some(_)) => return converted(),
        _ => {}
    }
    if is.name == FUNCTION {
        // An interface with one method, a delegate.
        return (!is_built_in(takes)).then_some(8);
    }
    if is.home.is_some() {
        return match takes.home {
            Some(_) => converted(),
            // What a type outside the project extends is not told.
            None if types.iter().any(|ty| ty.home.is_none())
                || IMPLIED.contains(&takes.name.as_str()) =>
            {
                Some(PERHAPS)
            }
            None => converted(),
        };
    }
    if takes.home.is_some() || takes.name == FUNCTION {
        return converted();
    }
    Some(PERHAPS)
}

/// Whether a plain value in `language` may be of `takes`, another type outside
/// the project: a number is a `Number`, and a text a `CharSequence`.
fn may_be(takes: &Type, language: &str) -> bool {
    match (language, takes.name.as_str()) {
        (_, FUNCTION | ARRAY | MAP | TUPLE) => false,
        ("java" | "kotlin", name) => {
            matches!(name, "Number" | "CharSequence") || IMPLIED.contains(&name)
        }
        ("c_sharp" | "vb_net", name) => {
            name.starts_with('I') && name[1..].starts_with(char::is_uppercase)
                || IMPLIED.contains(&name)
        }
        _ => true,
    }
}

fn is_outside(types: &[Type]) -> bool {
    types.iter().all(|ty| ty.home.is_none())
}

/// How closely a parameter written `takes`, which is `parameter`, takes the
/// argument written `is`, which is `argument`: [`closeness`], but for what the
/// types themselves do not have.
fn written_closeness(
    (is, argument): (Option<&str>, &Receiver),
    (takes, parameter): (&str, &Receiver),
    language: &str,
) -> Option<Closeness> {
    // An `object` is taken by nothing but what takes any value.
    if matches!(is, Some(":object" | ":Object" | ":Any")) {
        return (!matches!(parameter, Receiver::Of(_))).then_some(0);
    }
    let close = closeness(argument, parameter, language)?;
    // C#'s, Kotlin's and Swift's `int?` is no `int`, which is an `int?`.
    let is_nullable = |steps: &str| steps.starts_with(':') && steps.ends_with('?');
    let is_plain = match argument {
        Receiver::Of(types) => plain(&types[0].name).is_some_and(|plain| plain != Plain::Text),
        _ => false,
    };
    match (is.is_some_and(is_nullable), is_nullable(takes)) {
        (true, false) if is_plain && close < ANYTHING => None,
        (false, true) if is_plain => Some(close.saturating_add(1)),
        _ => Some(close),
    }
}

/// The parameter each of `arguments` is for; `None` when the function takes no
/// such arguments.
fn matched(
    arguments: &[(Option<&str>, Option<&str>)],
    parameters: &[Parameter<'_>],
    language: &str,
) -> Option<Vec<usize>> {
    // C#'s `cart.Add(order)` of `Add(this Cart cart, Order order)`.
    let first = usize::from(
        parameters.first().is_some_and(|first| first.is_receiver)
            && arguments.len() < parameters.len(),
    );
    let mut next = first;
    let mut places = Vec::with_capacity(arguments.len());
    for (at, (label, value)) in arguments.iter().enumerate() {
        let place = match label {
            Some(label) => parameters
                .iter()
                .position(|parameter| parameter.label == Some(label))?,
            None if language == "swift" => {
                // `each { … }` gives its last parameter without a label.
                let is_trailing = at + 1 == arguments.len() && *value == Some(":fn()");
                (next..parameters.len()).find(|&place| {
                    parameters[place].label.is_none()
                        || (is_trailing && place + 1 == parameters.len())
                })?
            }
            None => next,
        };
        let parameter = parameters.get(place)?;
        next = if parameter.is_variadic {
            place
        } else {
            place + 1
        };
        places.push(place);
    }
    // One without a default that nothing is given for.
    let is_left_out = |(place, parameter): (usize, &Parameter<'_>)| {
        place >= first && !parameter.is_optional && !places.contains(&place)
    };
    (!parameters.iter().enumerate().any(is_left_out)).then_some(places)
}

/// What is asked of a call's arguments and of the parameters they may be for:
/// the steps to one, the file they are written in, and the type around.
pub(super) type Asked = (String, String, Option<String>);

/// The parameters of `entry` that are to be followed, for a call that gives
/// `arguments`.
pub(super) fn asked_of(entry: &SymbolEntry) -> Vec<Asked> {
    let Some(list) = &entry.parameters else {
        return Vec::new();
    };
    parameters_of(list, &entry.language)
        .iter()
        .map(|parameter| parameter_asked(entry, parameter))
        .collect()
}

fn parameter_asked(entry: &SymbolEntry, parameter: &Parameter<'_>) -> Asked {
    (
        format!(":{}", type_text(parameter.ty, &entry.language)),
        entry.file_path.to_string_lossy().into_owned(),
        entry.owner.clone(),
    )
}

/// The type a parameter is written with; C++'s `char*` is a text.
fn type_text(ty: &str, language: &str) -> String {
    let words = || ty.split(|c: char| !(c.is_alphanumeric() || c == '_'));
    if matches!(language, "cpp" | "cuda")
        && ty.contains(['*', '['])
        && words().any(|word| matches!(word, "char" | "wchar_t"))
    {
        return "String".to_string();
    }
    ty.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Leave of `candidates`, equally good definitions of the name a call in
/// `language` gives the stored arguments `given`, those it may be of. `value`
/// gives what each argument is, by its place, and `parameter` what a
/// parameter is. When none takes them, none is left if `strictly`, else all.
pub(super) fn narrow(
    candidates: &mut Vec<&SymbolEntry>,
    given: &str,
    language: &str,
    strictly: bool,
    value: impl Fn(usize) -> Option<Receiver>,
    parameter: impl Fn(&Asked) -> Option<Receiver>,
) {
    let arguments = Argument::decode(given);
    let values: Vec<Receiver> = (0..arguments.len())
        .map(|at| value(at).unwrap_or(Receiver::Unknown))
        .collect();
    // Each that takes them: how closely it does each, and by which types.
    let mut taking: Vec<(&SymbolEntry, Vec<(Closeness, String)>)> = Vec::new();
    for &entry in candidates.iter() {
        let Some(list) = &entry.parameters else {
            // A type, whose constructors may take anything.
            return;
        };
        let mut parameters = parameters_of(list, &entry.language);
        // VB.NET's list does not say that the first is what it is called on.
        let needed = parameters.iter().filter(|it| !it.is_optional).count();
        if entry.language == "vb_net"
            && entry
                .arity
                .is_some_and(|arity| usize::from(arity.0) < needed)
            && let Some(first) = parameters.first_mut()
        {
            first.is_receiver = true;
        }
        // One that overrides another has its defaults, which are not written.
        if entry.arity.is_some_and(|arity| arity.takes(0)) {
            for parameter in &mut parameters {
                parameter.is_optional = true;
            }
        }
        let Some(places) = matched(&arguments, &parameters, language) else {
            continue;
        };
        let takes: Option<Vec<(Closeness, String)>> = places
            .iter()
            .zip(arguments.iter().zip(&values))
            .map(|(&place, ((_, is), value))| {
                let asked = parameter_asked(entry, &parameters[place]);
                let takes = parameter(&asked).unwrap_or(Receiver::Unknown);
                written_closeness((*is, value), (&asked.0, &takes), language)
                    .map(|closeness| (closeness, asked.0))
            })
            .collect();
        if let Some(mut takes) = takes {
            // One that takes no more than is given is nearer than one whose
            // defaults are used, and than one that takes any number.
            let left = parameters.len().saturating_sub(arguments.len());
            let any = parameters.iter().any(|parameter| parameter.is_variadic);
            let left = u8::try_from(left).unwrap_or(9).min(9) + 10 * u8::from(any);
            takes.push((left, String::new()));
            taking.push((entry, takes));
        }
    }
    if taking.is_empty() {
        if strictly {
            candidates.clear();
        }
        return;
    }
    let is_nearest = |one: &[(Closeness, String)]| {
        taking.iter().all(|(_, other)| {
            let is_other = !std::ptr::eq(one, other.as_slice());
            let pairs = || one.iter().zip(other);
            !is_other
                || (pairs().any(|((a, _), (b, _))| a < b)
                    && pairs().all(|((a, of), (b, than))| {
                        // What is not told may be either's.
                        a < b || (a == b && (*a < PERHAPS || of == than))
                    }))
        })
    };
    let nearest = taking
        .iter()
        .find(|(_, takes)| is_nearest(takes))
        .map(|(entry, _)| *entry);
    *candidates = match nearest {
        Some(nearest) => vec![nearest],
        None => taking.into_iter().map(|(entry, _)| entry).collect(),
    };
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;
    use std::sync::Arc;

    use super::*;
    use crate::parser::symbol_table::Reach;

    /// A function of `language` declared with the `parameters`, on `line`.
    fn function(language: &str, parameters: &str, line: u32) -> SymbolEntry {
        SymbolEntry {
            within: None,
            id: uuid::Uuid::new_v4(),
            name: "take".to_string(),
            file_path: PathBuf::from("/shop/till"),
            start_line: line,
            language: language.to_string(),
            entity_type: "function".to_string(),
            owner: Some("Till".to_string()),
            arity: None,
            parameters: Some(parameters.to_string()),
            reach: Reach::Any,
            is_object: false,
        }
    }

    /// What the stored chain `value` comes to where `Cart` is a type of the
    /// project's that extends its `Basket`, and every other name is no type
    /// of it.
    fn told(value: &str) -> Receiver {
        let of = |name: &str| {
            let mut ty = Type::outside(name, Vec::new());
            ty.home = matches!(name, "Cart" | "Basket").then_some(0);
            ty
        };
        let name = value.trim_start_matches(':').trim_end_matches('?');
        match name {
            "" | "object" | "Object" | "T" => Receiver::Unknown,
            "Cart" => Receiver::Of(Arc::new(vec![of("Cart"), of("Basket")])),
            name => Receiver::Of(Arc::new(vec![of(name)])),
        }
    }

    /// The places of those of `overloads` left for a call that gives the
    /// `values`.
    fn left(language: &str, overloads: &[&str], values: &[&str], strictly: bool) -> Vec<u32> {
        let functions: Vec<SymbolEntry> = (0u32..)
            .zip(overloads)
            .map(|(line, parameters)| function(language, parameters, line))
            .collect();
        let mut candidates: Vec<&SymbolEntry> = functions.iter().collect();
        let given = values.join("\u{1e}");
        assert_eq!(Argument::decode(&given).len(), values.len());
        narrow(
            &mut candidates,
            &given,
            language,
            strictly,
            |at| Argument::decode(&given)[at].1.map(told),
            |(written, _, _)| Some(told(written)),
        );
        candidates.iter().map(|entry| entry.start_line).collect()
    }

    #[test]
    fn a_call_is_of_the_overload_that_takes_what_it_gives() {
        let take = [
            "(String name)",
            "(Cart cart)",
            "(int count)",
            "(long count)",
        ];
        for (given, nearest) in [(":String", 0), (":Cart", 1), (":int", 2), (":long", 3)] {
            assert_eq!(left("java", &take, &[given], false), [nearest], "{given}");
        }
    }

    #[test]
    fn the_nearest_type_and_the_nearest_number_are_taken() {
        // A `Cart` is a `Basket`, and anything is an `Object`.
        let take = ["(Object any)", "(Basket basket)", "(Cart cart)"];
        assert_eq!(left("java", &take, &[":Cart"], false), [2]);
        assert_eq!(left("java", &take[..2], &[":Cart"], false), [1]);
        // An `int` widens to a `long` before a `double`; a `long` to no `int`.
        let take = ["(double by)", "(long by)"];
        assert_eq!(left("java", &take, &[":int"], false), [1]);
        assert_eq!(left("java", &["(int by)"], &[":long"], true), [0u32; 0]);
    }

    #[test]
    fn what_is_not_told_leaves_a_call_one_of_several() {
        let take = ["(String name)", "(Cart cart)"];
        assert_eq!(left("java", &take, &[""], false), [0, 1]);
        // Another argument may tell.
        let take = ["(String name, int by)", "(Cart cart, Cart other)"];
        assert_eq!(left("java", &take, &["", ":Cart"], false), [1]);
    }

    #[test]
    fn none_is_left_only_where_one_must_take_it() {
        let take = ["(String name)", "(int count)"];
        assert_eq!(left("java", &take, &[":Cart"], false), [0, 1]);
        assert_eq!(left("java", &take, &[":Cart"], true), [0u32; 0]);
    }

    #[test]
    fn a_nullable_value_is_taken_by_a_nullable_parameter() {
        let take = ["(int count)", "(int? count)"];
        assert_eq!(left("c_sharp", &take, &[":int"], false), [0]);
        assert_eq!(left("c_sharp", &take, &[":int?"], false), [1]);
    }

    #[test]
    fn a_function_without_defaults_left_over_is_nearer() {
        let take = ["(Cart cart, int by = 1)", "(Cart cart)"];
        assert_eq!(left("c_sharp", &take, &[":Cart"], false), [1]);
        // One that must be given what the call does not is none.
        let take = ["(Cart cart, int by)", "(Cart cart)"];
        assert_eq!(left("c_sharp", &take, &[":Cart"], false), [1]);
    }
}
