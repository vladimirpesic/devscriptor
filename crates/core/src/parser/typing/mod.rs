//! What a value is, as far as its own file tells: the steps from a name or a
//! type to it, evaluated once every file is known ([`crate::graph::typing`]).
//!
//! `cart.lines()[0].total()` calls a `total`; which one follows from what
//! `cart` is. The file says `cart` is a parameter of type `Cart`, and no more:
//! what `lines` gives is in `Cart`'s file. So the call's receiver is recorded
//! as a [`Chain`] — from `Cart`, what its `lines()` gives, an element of it —
//! and each file records what its names give ([`TypeFact`]): that `Cart`'s
//! `lines()` gives a `Vec<Line>`, that `Line` extends `Item`.

pub(crate) mod written;

/// One step from a value to another.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Step {
    /// Starts at a value of a type, as written: `Vec<Order>`.
    Typed(String),
    /// Starts at a name the function does not bind: a type, a function, a
    /// module, a variable of the file or of another. `self` and `this` are
    /// `self`.
    Name(String),
    /// Starts at the type, module or namespace that a path starts with:
    /// `fmt` of C++'s `fmt::format(fmt)`, whatever value is called so too.
    Path(String),
    /// Its member of this name, not called: `cart.items`, `Limits::MAX`.
    Member(String),
    /// What its method of this name gives: `cart.items()`, `Cart::new()`.
    Method(String),
    /// What it gives when called: `Cart()`, `make_cart()`.
    Call,
    /// One of what it holds: `orders[0]`, `for order in orders`.
    Element,
    /// What it holds once waited for or found present: `load().await?`,
    /// `Some(cart)`.
    Unwrapped,
    /// The same value as its type's supertypes see it: `super`, `base`.
    Super,
    /// One of several given together: the second is 1 in Go's
    /// `cart, err := load()`.
    Part(usize),
    /// What its method of this name passes to a function given to it, by that
    /// function's parameter: the `order` of `orders.map(order => …)`.
    Passed(String, usize),
    /// A list of it: `[cart]`.
    Listed,
    /// A value of this type when nothing else is told: `Cart` of
    /// `injector.get(Cart)`.
    Or(String),
}

/// The steps from a type or a name to a value.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Chain(pub(crate) Vec<Step>);

/// The name, as a stored chain, of a value of the function's own that the file
/// tells nothing of: what an import calls so is something else.
pub(crate) const UNTOLD: &str = "_";

/// Between the steps of a stored chain.
const SEPARATOR: char = '\t';

/// A longer chain is given up: what it starts from has long been lost.
const MAX_STEPS: usize = 12;

/// A longer type or name is given up.
const MAX_STEP_LEN: usize = 200;

/// A longer object's type is; only the members asked for are kept of one.
const MAX_LITERAL_LEN: usize = 8000;

impl Chain {
    /// The value of the type `text` writes, in one line.
    pub(crate) fn typed(text: &str) -> Option<Self> {
        // An object's type written in place ends its members with its lines.
        let is_literal = is_literal(text);
        let (between, longest) = if is_literal {
            ("\n", MAX_LITERAL_LEN)
        } else {
            (" ", MAX_STEP_LEN)
        };
        let text = if is_literal {
            text.lines().map(str::trim).collect::<Vec<_>>()
        } else {
            text.split_whitespace().collect::<Vec<_>>()
        }
        .join(between);
        (!text.is_empty() && text.len() <= longest).then(|| Self(vec![Step::Typed(text)]))
    }

    /// What the name `name` names.
    pub(crate) fn name(name: &str) -> Option<Self> {
        is_name(name).then(|| Self(vec![Step::Name(name.to_string())]))
    }

    /// What a path that starts with the name `name` names.
    pub(crate) fn path(name: &str) -> Option<Self> {
        is_name(name).then(|| Self(vec![Step::Path(name.to_string())]))
    }

    /// A value of the function's own that the file tells nothing of.
    pub(crate) fn untold() -> Self {
        Self(vec![Step::Name(UNTOLD.to_string())])
    }

    /// The object or type a member is of.
    pub(crate) fn own() -> Self {
        Self(vec![Step::Name("self".to_string())])
    }

    /// Whether it starts at what the name `name` names.
    pub(crate) fn starts_with(&self, name: &str) -> bool {
        matches!(self.0.first(), Some(Step::Name(first) | Step::Path(first)) if first == name)
    }

    /// Whether it starts at the object or type a member is of.
    pub(crate) fn starts_with_own(&self) -> bool {
        self.starts_with("self")
    }

    /// This value, then `step`; `None` when that is too long to follow.
    pub(crate) fn then(mut self, step: Step) -> Option<Self> {
        // `props.cart`, of a `props: { cart: Cart }`.
        if let ([Step::Typed(literal)], Step::Member(name)) = (self.0.as_slice(), &step)
            && is_literal(literal)
        {
            return written::field_of(literal, name).and_then(Self::typed);
        }
        let fits = match &step {
            Step::Member(name) | Step::Method(name) | Step::Passed(name, _) => is_name(name),
            _ => true,
        };
        (fits && self.0.len() < MAX_STEPS).then(|| {
            self.0.push(step);
            self
        })
    }

    /// The chain as stored: a step to a field, between tabs.
    pub(crate) fn encode(&self) -> String {
        let steps: Vec<String> = self
            .0
            .iter()
            .map(|step| match step {
                Step::Typed(text) if is_literal(text) => ":{}".to_string(),
                Step::Typed(text) => format!(":{text}"),
                Step::Name(name) => name.clone(),
                Step::Path(name) => format!("{name}::"),
                Step::Member(name) => format!(".{name}"),
                Step::Method(name) => format!(".{name}()"),
                Step::Call => "()".to_string(),
                Step::Element => "[]".to_string(),
                Step::Unwrapped => "?".to_string(),
                Step::Super => "^".to_string(),
                Step::Part(at) => format!("#{at}"),
                Step::Passed(name, at) => format!("&{at}{name}"),
                Step::Listed => "*".to_string(),
                Step::Or(text) => format!("|{text}"),
            })
            .collect();
        steps.join(&SEPARATOR.to_string())
    }

    /// The chain [`Self::encode`] stored as `text`; `None` for any other text.
    pub(crate) fn decode(text: &str) -> Option<Self> {
        let step = |text: &str| -> Option<Step> {
            let rest = text.get(1..).unwrap_or_default();
            Some(match text.chars().next()? {
                ':' => Step::Typed(rest.to_string()),
                '.' => match rest.strip_suffix("()") {
                    Some(name) => Step::Method(name.to_string()),
                    None => Step::Member(rest.to_string()),
                },
                '(' => Step::Call,
                '[' => Step::Element,
                '?' => Step::Unwrapped,
                '^' => Step::Super,
                '#' => Step::Part(rest.parse().ok()?),
                '&' => {
                    let name = rest.trim_start_matches(|c: char| c.is_ascii_digit());
                    let at = rest[..rest.len() - name.len()].parse().ok()?;
                    Step::Passed(name.to_string(), at)
                }
                '*' => Step::Listed,
                '|' => Step::Or(rest.to_string()),
                _ => match text.strip_suffix("::") {
                    Some(name) => Step::Path(name.to_string()),
                    None => Step::Name(text.to_string()),
                },
            })
        };
        text.split(SEPARATOR)
            .map(step)
            .collect::<Option<Vec<Step>>>()
            .filter(|steps| !steps.is_empty())
            .map(Self)
    }
}

/// Whether `text` is an object's type written in place: `{ cart: Cart }`.
fn is_literal(text: &str) -> bool {
    text.trim_start().starts_with('{')
}

/// Whether `text` is one name, to be stored as one.
fn is_name(text: &str) -> bool {
    text.len() <= MAX_STEP_LEN
        && text
            .chars()
            .next()
            .is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '@'))
        && !text.contains(|c: char| c.is_whitespace() || matches!(c, '(' | ')'))
}

/// What a file says a name is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum FactKind {
    /// A type, which gives the names of its parameters: `T,U`.
    Type,
    /// A type that is another by its declaration: `type Cart = Basket`.
    Alias,
    /// A type, of one it extends or implements.
    Supertype,
    /// A field, a property, a constant or a variable, of its value.
    Value,
    /// A function or method, of what calling it gives.
    Function,
    /// A function called as if it were a member of its first parameter's type,
    /// of that type: C#'s `static decimal Total(this Cart cart)`.
    Extension,
    /// A module written in a file of another name: Rust's `mod imp { … }`.
    Module,
}

impl FactKind {
    /// The kind as stored.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Type => "type",
            Self::Alias => "alias",
            Self::Supertype => "supertype",
            Self::Value => "value",
            Self::Function => "function",
            Self::Extension => "extension",
            Self::Module => "module",
        }
    }

    /// The kind stored as `text`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        [
            Self::Type,
            Self::Alias,
            Self::Supertype,
            Self::Value,
            Self::Function,
            Self::Extension,
            Self::Module,
        ]
        .into_iter()
        .find(|kind| kind.as_str() == text)
    }
}

/// The name of a [`FactKind::Supertype`] every type has: a trait Rust
/// implements for a type parameter.
pub(crate) const ANY_TYPE: &str = "*";

/// What a file says one of its names gives.
#[derive(Debug, Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TypeFact {
    /// The name.
    pub name: String,
    /// The type it is a member of; `None` for one of the file's own.
    pub owner: Option<String>,
    /// What it is.
    pub kind: FactKind,
    /// The value it gives, as a stored [`Chain`]; a type's parameters.
    pub gives: String,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A chain is read back as it was stored, whatever its steps.
    #[test]
    fn a_chain_is_read_back_as_stored() {
        let chain = Chain(vec![
            Step::Typed("Map<String, List<Order>>".to_string()),
            Step::Method("values".to_string()),
            Step::Passed("map".to_string(), 1),
            Step::Member("total".to_string()),
            Step::Call,
            Step::Element,
            Step::Unwrapped,
            Step::Super,
            Step::Part(12),
            Step::Listed,
            Step::Or("Cart".to_string()),
        ]);
        assert_eq!(Chain::decode(&chain.encode()), Some(chain));
        let named = Chain::own()
            .then(Step::Member("@cart".to_string()))
            .unwrap();
        assert_eq!(named.encode(), "self\t.@cart");
        assert_eq!(Chain::decode(&named.encode()), Some(named));
        assert_eq!(Chain::decode(""), None);
    }

    /// A name that would not read back is no step.
    #[test]
    fn what_is_no_name_makes_no_step() {
        assert_eq!(Chain::name("a b"), None);
        assert_eq!(Chain::name("#0"), None);
        assert_eq!(Chain::own().then(Step::Method("run()".to_string())), None);
        assert_eq!(
            Chain::typed("Cart\n  <Order>").unwrap().encode(),
            ":Cart <Order>"
        );
    }
}
