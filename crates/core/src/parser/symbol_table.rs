//! Lightweight symbol table for name resolution.
//!
//! It stores only the metadata resolution ranks definitions by — name, id,
//! file, start line, language and entity type — never bodies, and the imports
//! of the files whose references it resolves. Edges are derived a chunk of
//! sources at a time ([`crate::graph::resolve`]), each chunk with a table of
//! just the definitions its references name.

use crate::database::embeddings::split_identifier_tokens;
use crate::entities::{Entity, EntityId, is_type_definition};
use crate::parser::arity::Arity;
use crate::parser::cross_file::{ExternalSymbol, SymbolResolution, is_global};
use crate::parser::import_extraction::{ImportInfo, go_package_name};
use crate::parser::overloads::has_overloads;
use crate::parser::standard_methods::is_standard_method;
use crate::parser::typing::Chain;
use crate::utils::paths::shared_parts;
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

/// How many of several equally good definitions of a name a reference is
/// linked to unless configured otherwise. Each of those edges is marked
/// ambiguous (see [`Relationship::mark_ambiguous`](crate::entities::Relationship::mark_ambiguous)).
pub const DEFAULT_AMBIGUOUS_FANOUT: usize = 3;

/// Lightweight metadata for a single entity, sufficient for cross-file
/// symbol resolution without holding the entity body in RAM.
#[derive(Debug, Clone)]
pub struct SymbolEntry {
    /// Unique entity identifier
    pub id: EntityId,
    /// Entity name (used for resolution)
    pub name: String,
    /// File where the entity is defined
    pub file_path: PathBuf,
    /// Line the definition starts on (1-based); orders same-named
    /// definitions of one file.
    pub start_line: u32,
    /// Programming language
    pub language: String,
    /// Entity type string (function, class, etc.)
    pub entity_type: String,
    /// The type a function or constant is a member of (its `parent_class`):
    /// the one a qualified call's or use's qualifier names (`Order::new`,
    /// `cart.total()`, `ReeferLimits.MAX_CELSIUS`).
    pub owner: Option<String>,
    /// The type a type is written in, where its file has several of its name.
    pub within: Option<String>,
    /// How many arguments a function takes, where its language counts them.
    pub arity: Option<Arity>,
    /// The parameters a function declares, as written, where its language
    /// tells functions of one name apart by them.
    pub parameters: Option<String>,
    /// From where its name is that of it.
    pub reach: Reach,
    /// Whether it is Scala's `object` of its name, which a class may have too:
    /// `Cart(1)` is of the object, `new Cart(1)` and a type of the class.
    pub is_object: bool,
}

/// From where the name of a definition is that of it, as far as what is written
/// at the definition tells.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Reach {
    /// From wherever its language lets code see it.
    #[default]
    Any,
    /// From its own file: a C function declared `static`, and a macro, in a
    /// file that is no header.
    File,
    /// From its own file, being written in a function; from another only as a
    /// member of what that function gives: `createApp().listen()`.
    Function,
    /// From nowhere, so that no call is of it: a member only of the interface
    /// it names (C#'s `void ICollection.Clear()`), what a macro defines under
    /// another name (C's `TEST_IMPL(dlerror) { … }`), and a macro that gives a
    /// function of C's library the name another system has for it (`#define
    /// unlink _unlink`).
    Nowhere,
}

/// What of a definition's text decides its [`Reach`].
#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct Written<'a> {
    pub(crate) modifiers: Option<&'a str>,
    pub(crate) parameters: Option<&'a str>,
    pub(crate) return_type: Option<&'a str>,
    /// The interface it names as the one it implements a member of.
    pub(crate) implements: Option<&'a str>,
    /// The type it is a member of.
    pub(crate) owner: Option<&'a str>,
    /// The function it is written in.
    pub(crate) function: Option<&'a str>,
    /// A macro's, as written.
    pub(crate) definition: Option<&'a str>,
}

impl Reach {
    /// That of the definition `name` of `kind` in `file`, which is in
    /// `language`.
    pub(crate) fn of(
        kind: &str,
        name: &str,
        language: &str,
        file: &Path,
        written: Written<'_>,
    ) -> Self {
        let is_function = kind == "function";
        match language {
            // VB.NET's has a name of its own.
            "c_sharp" | "fsharp" if is_function && written.implements.is_some() => Self::Nowhere,
            "c" | "cpp" | "cuda" | "objective_c" => {
                let is_macros = |name: &str| {
                    name.contains(|c: char| c.is_ascii_uppercase())
                        && !name.contains(|c: char| c.is_ascii_lowercase())
                };
                let is_static = || {
                    written
                        .modifiers
                        .is_some_and(|text| text.split([',', ' ']).any(|word| word == "static"))
                };
                // `#define unlink _unlink`, where another system calls it so.
                let renames = is_global(name, "c")
                    && written.definition.is_some_and(|text| {
                        text.split_once(name).is_some_and(|(_, to)| {
                            let to = to.split("//").next().unwrap_or(to);
                            let to = to.split("/*").next().unwrap_or(to).trim();
                            to.starts_with('_') && to.trim_start_matches('_') == name
                        })
                    });
                let is_made = is_function
                    && written.parameters.is_none()
                    && written.return_type.is_some_and(is_macros);
                if renames || is_made {
                    Self::Nowhere
                } else if (kind == "macro" || is_function && written.owner.is_none() && is_static())
                    && is_c_source(file)
                {
                    Self::File
                } else {
                    Self::Any
                }
            }
            // A function that these define in another is there for all once
            // that one was called.
            "php" | "ruby" | "bash" => Self::Any,
            _ if is_function && written.function.is_some() => Self::Function,
            _ => Self::Any,
        }
    }
}

/// Whether the class `name`, of which `body` is the text or its start, is an
/// `object` in Scala.
pub(crate) fn is_object(name: &str, language: &str, body: &str) -> bool {
    language == "scala"
        && body
            .split_whitespace()
            .take_while(|word| *word != "class")
            .zip(body.split_whitespace().skip(1))
            .any(|(word, next)| word == "object" && next.starts_with(name))
}

/// Whether `file` is one that a C compiler is given, which others do not
/// include.
fn is_c_source(file: &Path) -> bool {
    file.extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            matches!(
                extension.to_ascii_lowercase().as_str(),
                "c" | "cc" | "cpp" | "cxx" | "c++" | "cu" | "m" | "mm"
            )
        })
}

/// Leaves of equally good definitions those that take what a call gives; when
/// none does, none if told to be strict, else all.
pub(crate) type Narrow<'a> = &'a dyn Fn(&mut Vec<&SymbolEntry>, bool);

/// What a call gives, which tells functions of one name apart.
#[derive(Clone, Copy, Default)]
pub struct Given<'a> {
    /// How many arguments, when its syntax tells.
    pub count: Option<u8>,
    /// Tells which definitions take the arguments.
    pub(crate) narrow: Option<Narrow<'a>>,
    /// Whether a definition that does not take the arguments is no candidate,
    /// though it is the only one.
    pub(crate) strictly: bool,
}

impl std::fmt::Debug for Given<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Given")
            .field("count", &self.count)
            .field("narrow", &self.narrow.is_some())
            .finish()
    }
}

impl From<Option<u8>> for Given<'_> {
    fn from(count: Option<u8>) -> Self {
        Self {
            count,
            narrow: None,
            strictly: false,
        }
    }
}

impl SymbolEntry {
    /// Build a [`SymbolEntry`] from a full [`Entity`], extracting only the
    /// metadata needed for cross-file analysis.
    pub fn from_entity(entity: &Entity) -> Self {
        Self {
            id: entity.id(),
            name: entity.name().to_string(),
            file_path: PathBuf::from(entity.file_path()),
            start_line: entity.location().start_line,
            language: entity.language().to_string(),
            entity_type: entity.entity_type().to_string(),
            owner: match entity {
                Entity::Function(f) => f.parent_class.clone(),
                Entity::Constant(c) => c.parent_class.clone(),
                _ => None,
            },
            within: None,
            is_object: matches!(
                entity,
                Entity::Class(class) if is_object(&class.name, &class.language, &class.body)
            ),
            arity: match entity {
                Entity::Function(f) => Arity::of_declared(
                    f.parameters.as_deref().unwrap_or("()"),
                    &f.language,
                    f.modifiers.as_deref(),
                ),
                _ => None,
            },
            reach: Reach::of(
                entity.entity_type(),
                entity.name(),
                entity.language(),
                Path::new(entity.file_path()),
                match entity {
                    Entity::Function(f) => Written {
                        modifiers: f.modifiers.as_deref(),
                        parameters: f.parameters.as_deref(),
                        return_type: f.return_type.as_deref(),
                        implements: f.implements.as_deref(),
                        owner: f.parent_class.as_deref(),
                        function: f.parent_function.as_deref(),
                        definition: None,
                    },
                    Entity::Macro(m) => Written {
                        definition: Some(&m.body),
                        ..Written::default()
                    },
                    _ => Written::default(),
                },
            ),
            parameters: match entity {
                Entity::Function(f) if has_overloads(&f.language) => {
                    Some(f.parameters.clone().unwrap_or_else(|| "()".to_string()))
                }
                _ => None,
            },
        }
    }
}

/// What a qualifier has in place of what no short name tells: `….total()` for
/// a chained call over several lines.
pub(crate) const UNNAMED: &str = "…";

/// The qualifier of a Rust macro's call (`matches!(…)`), which names a macro
/// and never a function.
pub(crate) const MACRO: &str = "!";

/// What a reference to a type or of an import is qualified with where that is
/// no path.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Taken<'a> {
    /// The definitions of the name on these lines of the file itself, which
    /// are those seen from where it is written.
    At(&'a str),
    /// The name, from this module: `from shop import Cart`.
    From(&'a str),
    /// This module, of whose name the reference has the last part: `import
    /// shop.cart`.
    Module(&'a str),
    /// The type of the name that is after this path, which is made: Java's
    /// `new Cart.Item()`, Ruby's `Shop::Cart.new`. Without a path where a name
    /// alone may be called too: Scala's `new Cart()`.
    Made(&'a str),
    /// The name in this namespace and no other: PHP's `\Shop`, `\` for none.
    Under(&'a str),
}

impl<'a> Taken<'a> {
    /// What the qualifier `written` says is taken; `None` when it is a path or
    /// a value, which starts with no such word and a space.
    pub(crate) fn read(written: &'a str) -> Option<Self> {
        let (kind, module) = written.split_once(' ')?;
        match kind {
            "at" if module.starts_with(|c: char| c.is_ascii_digit()) => Some(Self::At(module)),
            "from" => Some(Self::From(module)),
            "module" => Some(Self::Module(module)),
            "made" => Some(Self::Made(module)),
            "under" if module.starts_with('\\') => Some(Self::Under(module)),
            _ => None,
        }
    }
}

impl std::fmt::Display for Taken<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::At(lines) => write!(f, "at {lines}"),
            Self::From(module) => write!(f, "from {module}"),
            Self::Module(module) => write!(f, "module {module}"),
            Self::Made(path) => write!(f, "made {path}"),
            Self::Under(namespace) => write!(f, "under {namespace}"),
        }
    }
}

/// The type a call's qualifier names, whose members it calls: its last
/// segment — `Order` of `crate::order::Order` or `Order::new`, `Vec` of
/// `Vec::<u8>::new`, `cart` of `self.cart`, `Cart` of `new Cart()` — or, for
/// `self`, `this`, `Self` and `static`, Python's `cls` and VB.NET's `Me`, the
/// type the caller is a member of.
pub(crate) fn qualifier_owner<'a>(
    qualifier: &'a str,
    caller_owner: Option<&'a str>,
) -> Option<&'a str> {
    match last_segment(qualifier) {
        "self" | "this" | "Self" | "static" | "cls" | "Me" | "MyClass" => caller_owner,
        "" => None,
        other => Some(other),
    }
}

/// The last segment of a qualifier, without its type arguments (a path's `::`
/// ends it: `Vec::<u8>::`), its arguments when it is a call (`cart` of
/// `self.cart(id)`) or the parentheses around it.
pub(crate) fn last_segment(qualifier: &str) -> &str {
    let mut text = qualifier.trim().trim_end_matches(':');
    while text.ends_with(')') {
        match opening(text, '(', ')') {
            Some(0) => text = text[1..text.len() - 1].trim(),
            Some(at) => {
                text = text[..at].trim_end();
                break;
            }
            None => break,
        }
    }
    if text.ends_with('>')
        && let Some(at) = opening(text, '<', '>')
    {
        text = text[..at].trim_end_matches(':');
    }
    text.rsplit(|c: char| matches!(c, '.' | ':' | '\\' | '>') || c.is_whitespace())
        .find(|segment| !segment.is_empty())
        .unwrap_or(text)
        .trim_start_matches(['$', '@', '&', '*', '!'])
        .trim()
}

/// Where the bracket that closes at the end of `text` opens.
fn opening(text: &str, open: char, close: char) -> Option<usize> {
    let mut depth = 0usize;
    for (at, c) in text.char_indices().rev() {
        if c == close {
            depth += 1;
        } else if c == open {
            depth = depth.saturating_sub(1);
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

/// What a call's qualifier and name say of the definitions the call may be of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallScope<'a> {
    /// Unqualified, or qualified by what says no more than the name does
    /// (Rust's `crate::`, `super::`, `self::`): any definition of the name.
    Any,
    /// Unqualified, in a language where a type's function is never called so
    /// ([`needs_receiver`]): what is of no type, or the type itself (`Cart()`).
    Free,
    /// Unqualified in a member of this type, in a language where that may be
    /// a call of another of its members ([`calls_own_members`]): those first,
    /// then what is of no type.
    Own(&'a str),
    /// A Rust macro's call: only a macro.
    Macro,
    /// A value (`cart.total()`, `self.total()`), of a type the index cannot
    /// tell: the members of a type it is named after rank first.
    Receiver {
        /// What the value is named after: the qualifier's last segment, or
        /// the caller's own type for `self` and `this`.
        named: &'a str,
        /// The name its expression starts with (`os` of `os.path`, `Agent` of
        /// `Agent::new(x)`): one an import binds makes the call the module's.
        head: &'a str,
        /// Whether it is what a call gives (`Agent::new(x)`), which may be of
        /// another module than its head.
        given: bool,
    },
    /// A value calling a method the language's standard types have
    /// (`items.len()`, `dir.path()`; see
    /// [`is_standard_method`](super::standard_methods::is_standard_method)):
    /// only a member of a type it is named after, as anything else is the
    /// standard type's, which the index does not hold. Resolved by name, such
    /// calls would be most of those guessed, nearly all wrong.
    Standard {
        /// As [`Self::Receiver`]'s.
        named: &'a str,
        /// As [`Self::Receiver`]'s.
        head: &'a str,
        /// As [`Self::Receiver`]'s.
        given: bool,
    },
    /// A path (`Order::new`, `money::round`, `std::abs`, `Self::fee`): a
    /// member of the type it names or a function of the module it names, and
    /// nothing else — a path to neither is to code outside the index, so a
    /// `Vec::new()` is no call of whichever `new` the index holds.
    Path(&'a str),
}

impl<'a> CallScope<'a> {
    /// The scope of a call of `name` qualified by `qualifier` — a path when it
    /// ends in `::`, as the parser records one, else a value — made in a
    /// member of `caller_owner`, in `language`.
    #[must_use]
    pub fn of(
        qualifier: Option<&'a str>,
        caller_owner: Option<&'a str>,
        name: &str,
        language: &str,
    ) -> Self {
        let Some(qualifier) = qualifier else {
            return match caller_owner {
                Some(owner) if calls_own_members(language) => Self::Own(owner),
                _ if needs_receiver(language) => Self::Free,
                _ => Self::Any,
            };
        };
        if qualifier == MACRO {
            return Self::Macro;
        }
        match Taken::read(qualifier) {
            Some(Taken::Under(_)) => return Self::Free,
            Some(_) => return Self::Any,
            None => {}
        }
        if !qualifier.ends_with("::") {
            let Some(named) = qualifier_owner(qualifier, caller_owner) else {
                return Self::Any;
            };
            let head = qualifier
                .trim_start_matches(['$', '@'])
                .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                .next()
                .unwrap_or_default();
            let given = qualifier.contains(['(', '…']);
            return if is_standard_method(name, language) {
                Self::Standard { named, head, given }
            } else {
                Self::Receiver { named, head, given }
            };
        }
        match last_segment(qualifier) {
            // Rust's paths from the crate's root, a parent or the module itself.
            "crate" | "super" => Self::Any,
            "self" if language == "rust" => Self::Any,
            // PHP's `parent::`, the supertype the index does not tell.
            "parent" => Self::Any,
            _ => qualifier_owner(qualifier, caller_owner).map_or(Self::Any, Self::Path),
        }
    }

    /// How well a definition that is a member of `owner` (`None`: of no type)
    /// fits what the qualifier names, best first: a member of the type a path
    /// names, or of one a value is named after ([`named_after`]) — what a call
    /// gives only when the call has the type's own name (`Cart()`,
    /// `self.cart()`); then one of the type a chain of calls starts with
    /// (`CartBuilder::new().owner(id).build()`), as each of a builder's
    /// methods gives the builder; `None` for any other.
    pub(crate) fn owner_rank(self, owner: Option<&str>) -> Option<u8> {
        let owner = owner?;
        match self {
            Self::Any | Self::Free | Self::Macro => None,
            Self::Own(own) => (owner == own).then_some(0),
            Self::Receiver { named, head, given } | Self::Standard { named, head, given } => {
                if given {
                    same_type_name(owner, named).then_some(0).or_else(|| {
                        (head.starts_with(char::is_uppercase) && same_type_name(owner, head))
                            .then_some(1)
                    })
                } else {
                    named_after(named, owner).then_some(0)
                }
            }
            Self::Path(path) => same_type_name(owner, path).then_some(0),
        }
    }

    /// Whether a definition that is a member of `owner` is a member of a type
    /// the qualifier names ([`Self::owner_rank`]).
    pub(crate) fn names_owner(self, owner: Option<&str>) -> bool {
        self.owner_rank(owner).is_some()
    }

    /// The name a value's expression starts with, which an import may bind.
    pub(crate) fn head(self) -> Option<&'a str> {
        match self {
            Self::Receiver { head, .. } | Self::Standard { head, .. } => Some(head),
            Self::Any | Self::Free | Self::Own(_) | Self::Macro | Self::Path(_) => None,
        }
    }

    /// The scope of the same call, made on what `receiver` gives: when that
    /// starts at anything but the name the call's expression does, the name is
    /// of a value of the function's own, though an import binds it too.
    pub(crate) fn on(self, receiver: Option<&Chain>) -> Self {
        let is_local = match (receiver, self.head()) {
            (Some(receiver), Some(head)) => !receiver.starts_with(head),
            _ => false,
        };
        match self {
            _ if !is_local => self,
            Self::Receiver { named, given, .. } => Self::Receiver {
                named,
                head: "",
                given,
            },
            Self::Standard { named, given, .. } => Self::Standard {
                named,
                head: "",
                given,
            },
            other => other,
        }
    }

    /// What the value the call is on is called.
    pub(crate) const fn named(self) -> Option<&'a str> {
        match self {
            Self::Receiver { named, .. } | Self::Standard { named, .. } => Some(named),
            _ => None,
        }
    }

    /// Whether the call is on what another call gives.
    fn is_given(self) -> bool {
        matches!(
            self,
            Self::Receiver { given: true, .. } | Self::Standard { given: true, .. }
        )
    }

    /// The module or type a path names, whose definitions resolution must
    /// read as well as the name's.
    #[must_use]
    pub fn path(self) -> Option<&'a str> {
        match self {
            Self::Path(path) => Some(path),
            _ => None,
        }
    }
}

/// Whether `file` is the module `module` names: named after it (`money.rs`,
/// `geo.cpp`), or the `mod.rs`, `index` or `__init__` of a directory named
/// after it.
pub(crate) fn names_module(file: &Path, module: &str) -> bool {
    let stem = file
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("");
    if matches!(stem, "mod" | "index" | "__init__") {
        file.parent()
            .and_then(|dir| dir.file_name())
            .and_then(|dir| dir.to_str())
            .is_some_and(|dir| same_type_name(dir, module))
    } else {
        same_type_name(stem, module)
    }
}

/// Whether the directory `file` is in has the name `name`.
fn in_directory_named(file: &Path, name: &str) -> bool {
    file.parent()
        .and_then(Path::file_name)
        .and_then(|dir| dir.to_str())
        .is_some_and(|dir| same_type_name(dir, name))
}

/// Whether a value named `value` is named after the type `ty`: by its name
/// ([`same_type_name`]: `cart` for `Cart`, `order_service` for
/// `OrderService`), or by its last words (`queue` for `PromptQueue`,
/// `registry` for `ToolRegistry`).
pub(crate) fn named_after(value: &str, ty: &str) -> bool {
    if same_type_name(ty, value) {
        return true;
    }
    let (value, ty) = (split_identifier_tokens(value), split_identifier_tokens(ty));
    !value.is_empty()
        && ty
            .strip_suffix(value.as_str())
            .is_some_and(|before| before.ends_with(' '))
}

/// Whether `owner` and `named` name one type: the same but for case and
/// underscores, as a receiver is commonly named after its type (`cart` for
/// `Cart`, `order_service` for `OrderService`).
pub(crate) fn same_type_name(owner: &str, named: &str) -> bool {
    fn normal(name: &str) -> impl Iterator<Item = char> {
        name.chars()
            .filter(|c| *c != '_')
            .flat_map(char::to_lowercase)
    }
    normal(owner).eq(normal(named))
}

/// Whether an entity of the kind `entity_type` is what `language` names where
/// it writes a type: a type, or a module, where one has functions as a type
/// does.
fn names_type(entity_type: &str, language: &str) -> bool {
    is_type_definition(entity_type)
        || (entity_type == "module" && matches!(language, "ruby" | "fsharp"))
}

/// Whether a name used as a value may be of an entity of the kind
/// `entity_type`: a function, a constant or, where types are values as well
/// (`except CartError`, `providers: [CartService]`), a type.
pub(crate) fn is_value_definition(entity_type: &str, language: &str) -> bool {
    matches!(entity_type, "function" | "constant")
        || (matches!(
            language,
            "python" | "ruby" | "javascript" | "typescript" | "tsx" | "vue" | "svelte" | "dart"
        ) && names_type(entity_type, language))
}

/// What a reference names, which decides the definitions that fit it best.
#[derive(Debug, Clone, Copy)]
enum Reference<'a> {
    /// A plain name: any definition.
    Name,
    /// A call with these arguments: any definition, one that takes them first.
    Call(Given<'a>),
    /// A call on a value in a language where that is always one of a member
    /// ([`calls_members_only`]): any definition but a function of no type.
    Member(Given<'a>),
    /// A call on nothing in a language where that is never one of a member:
    /// any definition but a type's function.
    Free(Given<'a>),
    /// A type annotation: a type definition before any other definition of the
    /// name.
    Type,
    /// A name used as a value (a constant or property read, a function
    /// passed): only a constant or a function definition.
    Value,
}

impl<'a> Reference<'a> {
    /// What the reference gives, when it is a call.
    fn given(self) -> Given<'a> {
        match self {
            Self::Call(given) | Self::Member(given) | Self::Free(given) => given,
            Self::Name | Self::Type | Self::Value => Given::default(),
        }
    }

    const fn is_value(self) -> bool {
        matches!(self, Self::Value)
    }

    /// What a reference made in `scope` names, which may be less than what
    /// one anywhere does.
    fn within(self, scope: CallScope<'_>, language: Option<&str>) -> Self {
        match (scope, self) {
            (CallScope::Receiver { .. }, Self::Call(given))
                if language.is_some_and(calls_members_only) =>
            {
                Self::Member(given)
            }
            (CallScope::Free, Self::Call(given)) => Self::Free(given),
            (_, reference) => reference,
        }
    }
}

/// Lightweight in-memory symbol table for name resolution: the definitions a
/// set of references may resolve to, and the imports of the files they are
/// made in. It holds no entity bodies.
#[derive(Debug, Default)]
pub struct SymbolTable {
    /// Primary storage — flat Vec for cache-friendly iteration.
    entries: Vec<SymbolEntry>,
    /// name → indices into `entries` (for global lookup).
    by_name: HashMap<String, Vec<usize>>,
    /// file path → indices into `entries` (for local-preference lookup).
    by_file: HashMap<PathBuf, Vec<usize>>,
    /// EntityId → index into `entries` (for fast ID-based lookup).
    by_id: HashMap<EntityId, usize>,
    /// The names all of whose definitions were added.
    whole: HashSet<String>,
    /// Import mappings per file.
    imports: HashMap<PathBuf, Vec<ImportInfo>>,
    /// External symbols (standard library, built-ins).
    external_symbols: HashMap<String, ExternalSymbol>,
}

impl SymbolTable {
    /// Create an empty symbol table.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Reserve capacity for `n` entries to avoid repeated reallocation.
    pub fn reserve(&mut self, n: usize) {
        self.entries.reserve(n);
        self.by_name.reserve(n);
        self.by_file.reserve(n / 10); // heuristic: ~10 entities per file
        self.by_id.reserve(n);
    }

    /// Add a single entity to the table.
    pub fn add_entity(&mut self, entity: &Entity) {
        let entry = SymbolEntry::from_entity(entity);
        self.add_entry(entry);
    }

    /// Add a pre-built [`SymbolEntry`] to storage and every lookup index.
    pub fn add_entry(&mut self, entry: SymbolEntry) {
        let idx = self.entries.len();
        self.by_name
            .entry(entry.name.clone())
            .or_default()
            .push(idx);
        self.by_file
            .entry(entry.file_path.clone())
            .or_default()
            .push(idx);
        self.by_id.insert(entry.id, idx);
        self.entries.push(entry);
    }

    /// Add `entries`, all the definitions of `names`.
    pub(crate) fn add_whole(&mut self, names: Vec<String>, entries: Vec<SymbolEntry>) {
        for entry in entries {
            self.add_entry(entry);
        }
        self.whole.extend(names);
    }

    /// Whether every definition of `name` was added.
    pub(crate) fn has_whole(&self, name: &str) -> bool {
        self.whole.contains(name)
    }

    /// Add import information for a file.
    pub fn add_imports(&mut self, file_path: &Path, imports: Vec<ImportInfo>) {
        self.imports.insert(file_path.to_path_buf(), imports);
    }

    /// Whether `file` imports `name` by that name (`import { fmt } from …`),
    /// not through a wildcard.
    #[must_use]
    pub fn imports_name(&self, file: &Path, name: &str) -> bool {
        self.imports.get(file).is_some_and(|imports| {
            imports
                .iter()
                .any(|i| !i.is_wildcard && i.local_name == name)
        })
    }

    /// The imports of `file`, none when it has none or they were not added.
    pub(crate) fn imports_of(&self, file: &Path) -> &[ImportInfo] {
        self.imports.get(file).map_or(&[], Vec::as_slice)
    }

    /// Look up an entry by entity ID.
    #[must_use]
    pub fn get_by_id(&self, id: EntityId) -> Option<&SymbolEntry> {
        self.by_id.get(&id).and_then(|&idx| self.entries.get(idx))
    }

    /// Look up an entity by name (any file), the same one every run.
    #[must_use]
    pub fn find_by_name(&self, name: &str) -> Option<&SymbolEntry> {
        let indices = self.by_name.get(name)?;
        let (best, _) = self.best_candidates(
            indices,
            Path::new(""),
            None,
            Reference::Name,
            CallScope::Any,
            1,
        );
        best.first().copied()
    }

    /// The best of several same-named candidates for a reference from
    /// `current_file`, at most `cap` of them, in an order that is the same in
    /// every run and every checkout, together with how many tied before the
    /// cap.
    ///
    /// Entries are appended as files finish parsing, in parallel, so taking
    /// the first match would make the target of an ambiguous call differ from
    /// run to run. Ranked, best first: a member of the type a qualified call names,
    /// a type definition for a [`Reference::Type`], the caller's `language`,
    /// then the most leading directories in common with the caller (its own
    /// package before a distant one). A call through a path has only what the
    /// path names among its candidates (see [`Self::of_path`]), and one of a
    /// standard type's method only the members of a type its value is named
    /// after (see [`CallScope::Standard`]). Every entry of
    /// the best rank is a candidate, ordered by file path, start line and
    /// entity id. File paths within one tree sort the same in every checkout;
    /// the id hashes the absolute path, so it decides only between
    /// definitions that start on the same line.
    fn best_candidates<'a>(
        &'a self,
        indices: &[usize],
        current_file: &Path,
        language: Option<&str>,
        reference: Reference<'_>,
        scope: CallScope<'_>,
        cap: usize,
    ) -> (Vec<&'a SymbolEntry>, usize) {
        let dir = current_file.parent().unwrap_or(current_file);
        // What is written in a function of another file goes by no name here.
        let is_hidden =
            |entry: &SymbolEntry| entry.reach == Reach::Function && entry.file_path != current_file;
        let rank = |entry: &SymbolEntry| {
            (
                // A member of the type a qualified call names first.
                match (scope, entry.owner.as_deref()) {
                    (CallScope::Own(_), None) => 1,
                    _ if is_hidden(entry) => u8::MAX,
                    (_, owner) => scope.owner_rank(owner).unwrap_or(u8::MAX),
                },
                matches!(reference, Reference::Type) && !is_type_definition(&entry.entity_type),
                matches!(reference, Reference::Type) == entry.is_object,
                language.is_some_and(|lang| entry.language != lang),
                std::cmp::Reverse(shared_parts(dir, &entry.file_path)),
            )
        };
        let entries = indices
            .iter()
            .filter_map(|&idx| self.entries.get(idx))
            .filter(|entry| {
                entry.file_path == current_file
                    || match entry.reach {
                        Reach::File => self.includes(current_file, &entry.file_path),
                        Reach::Function => matches!(scope, CallScope::Receiver { .. }),
                        Reach::Any | Reach::Nowhere => true,
                    }
            })
            .filter(|entry| match reference {
                Reference::Value => is_value_definition(&entry.entity_type, &entry.language),
                // F#'s `Cart()` makes a `Cart` of the module `Cart`.
                Reference::Call(_) | Reference::Member(_) | Reference::Free(_)
                    if matches!(entry.entity_type.as_str(), "module" | "namespace") =>
                {
                    false
                }
                // Java and PHP call no value; a member read is given nothing.
                Reference::Call(given) | Reference::Member(given) | Reference::Free(given)
                    if entry.reach == Reach::Nowhere
                        || given.count.is_some()
                            && entry.entity_type == "constant"
                            && matches!(entry.language.as_str(), "java" | "php") =>
                {
                    false
                }
                Reference::Member(_) => entry.owner.is_some() || entry.entity_type != "function",
                Reference::Free(_) => {
                    (entry.owner.is_none() || entry.entity_type != "function")
                        && !(entry.language == "rust"
                            && matches!(entry.entity_type.as_str(), "type_alias" | "trait"))
                }
                Reference::Name | Reference::Call(_) | Reference::Type => true,
            })
            .filter(|entry| match scope {
                CallScope::Path(path) => self.of_path(entry, path),
                CallScope::Standard { .. } => scope.names_owner(entry.owner.as_deref()),
                // A value's member is the type's it is named after: `o.size`
                // is no constant `size` of another type, as a call of `size`
                // through `o` might be the only one.
                CallScope::Receiver { .. } => {
                    !reference.is_value() || scope.names_owner(entry.owner.as_deref())
                }
                CallScope::Macro => entry.entity_type == "macro",
                CallScope::Any | CallScope::Free | CallScope::Own(_) => true,
            });
        // Those that take what the call gives, when any does.
        let takes = |entry: &SymbolEntry| match (entry.arity, reference.given().count) {
            (Some(arity), Some(arguments)) => arity.takes(arguments),
            _ => true,
        };
        let any_takes = entries.clone().any(takes);
        let ranked: Vec<_> = entries
            .filter(|entry| !any_takes || takes(entry))
            .map(|entry| (rank(entry), entry))
            .collect();
        let Some(best) = ranked.iter().map(|(rank, _)| *rank).min() else {
            return (Vec::new(), 0);
        };
        let mut candidates: Vec<&SymbolEntry> = ranked
            .into_iter()
            .filter(|(rank, _)| *rank == best)
            .map(|(_, entry)| entry)
            .collect();
        let given = reference.given();
        if (candidates.len() > 1 || given.strictly)
            && let Some(narrow) = given.narrow
        {
            narrow(&mut candidates, given.strictly);
        }
        candidates.sort_by(|a, b| {
            a.file_path
                .cmp(&b.file_path)
                .then(a.start_line.cmp(&b.start_line))
                .then(a.id.cmp(&b.id))
        });
        let total = candidates.len();
        candidates.truncate(cap);
        (candidates, total)
    }

    /// The definitions of `name` in `file`, at most `cap`, earliest first;
    /// `None` when the file does not define the name. A file's own
    /// definitions shadow every other.
    fn same_file_candidates(
        &self,
        name: &str,
        file: &Path,
        reference: Reference<'_>,
        scope: CallScope<'_>,
        cap: usize,
    ) -> Option<(Vec<&SymbolEntry>, usize)> {
        // Of the names in the file and the definitions of the name, whichever
        // are fewer: a file may define ten thousand, and a name be defined in
        // as many files.
        let (in_file, named) = (self.by_file.get(file)?, self.by_name.get(name)?);
        let fewer = if named.len() < in_file.len() {
            named
        } else {
            in_file
        };
        let indices: Vec<usize> = fewer
            .iter()
            .copied()
            .filter(|&idx| {
                self.entries
                    .get(idx)
                    .is_some_and(|entry| entry.name == name && entry.file_path == file)
            })
            .collect();
        (!indices.is_empty())
            .then(|| self.best_candidates(&indices, file, None, reference, scope, cap))
    }

    /// Whether `entry` is what a call through the path `path` may be of: a
    /// member of the type the path names, or a function of the module it
    /// names — of a file named after it ([`names_module`]), of one holding
    /// a module or namespace of its name (`mod money { … }`,
    /// `namespace geo { … }`), or, in C++, whose headers often open their
    /// namespace with a macro, of one in the directory of its name
    /// (`include/fmt/core.h` for `fmt::`).
    fn of_path(&self, entry: &SymbolEntry, path: &str) -> bool {
        match entry.owner.as_deref() {
            Some(owner) => same_type_name(owner, path),
            None => {
                names_module(&entry.file_path, path)
                    || (matches!(entry.language.as_str(), "c" | "cpp" | "cuda")
                        && in_directory_named(&entry.file_path, path))
                    || self.by_name.get(path).is_some_and(|indices| {
                        indices.iter().any(|&idx| {
                            self.entries.get(idx).is_some_and(|module| {
                                matches!(module.entity_type.as_str(), "module" | "namespace")
                                    && module.file_path == entry.file_path
                            })
                        })
                    })
            }
        }
    }

    /// The best definitions of `name` anywhere, at most `cap`, for a
    /// reference from `current_file` in `language` (when not given, the
    /// language of the file's first entry): the caller's language first
    /// (same-language module resolution), then the nearest.
    fn project_candidates(
        &self,
        name: &str,
        current_file: &Path,
        language: Option<&str>,
        reference: Reference<'_>,
        scope: CallScope<'_>,
        cap: usize,
    ) -> (Vec<&SymbolEntry>, usize) {
        let caller_lang = language.or_else(|| {
            self.by_file
                .get(current_file)
                .and_then(|ids| ids.first())
                .and_then(|&idx| self.entries.get(idx))
                .map(|e| e.language.as_str())
        });
        let Some(indices) = self.by_name.get(name) else {
            return (Vec::new(), 0);
        };
        // A definition in a language whose code cannot call the caller's is no
        // candidate: a shell script running `export_report` runs a program,
        // not the Rust function of that name ([`language_family`]). A name
        // used as a value is looked for beside the caller only — a Go
        // package's other files — through an import, or as a member of the
        // type its qualifier names: a name that is a variable shares it with
        // constants and functions anywhere.
        let family = caller_lang.map(language_family);
        let dir = current_file.parent();
        let indices: Vec<usize> = indices
            .iter()
            .copied()
            .filter(|&idx| {
                self.entries.get(idx).is_some_and(|entry| {
                    family.is_none_or(|family| language_family(&entry.language) == family)
                        && (!reference.is_value()
                            || entry.file_path.parent() == dir
                            || scope.names_owner(entry.owner.as_deref()))
                })
            })
            .collect();
        self.best_candidates(&indices, current_file, caller_lang, reference, scope, cap)
    }

    /// Whether several definitions have the name `name`.
    pub(crate) fn has_several(&self, name: &str) -> bool {
        self.by_name.get(name).is_some_and(|found| found.len() > 1)
    }

    /// Look up entities by name with file preference (tries current file
    /// first), the same one every run.
    #[must_use]
    pub fn find_prefer_local(&self, name: &str, current_file: &Path) -> Option<&SymbolEntry> {
        let (best, _) = self
            .same_file_candidates(name, current_file, Reference::Name, CallScope::Any, 1)
            .unwrap_or_else(|| {
                self.project_candidates(
                    name,
                    current_file,
                    None,
                    Reference::Name,
                    CallScope::Any,
                    1,
                )
            });
        best.first().copied()
    }

    /// The best definitions of `name`, at most `cap`, preferring those of the
    /// module `module` names ([`Self::in_module`]); the best anywhere when the
    /// module defines none.
    fn find_in_module(
        &self,
        name: &str,
        module: &str,
        current_file: &Path,
        reference: Reference<'_>,
        scope: CallScope<'_>,
        cap: usize,
    ) -> (Vec<&SymbolEntry>, usize) {
        let in_module = self.in_module(name, module, current_file);
        if !in_module.is_empty() {
            return self.best_candidates(&in_module, current_file, None, reference, scope, cap);
        }

        // Fall back to the best match globally.
        let Some(indices) = self.by_name.get(name) else {
            return (Vec::new(), 0);
        };
        self.best_candidates(indices, current_file, None, reference, scope, cap)
    }

    /// The definitions of `name` in the module `module` names, imported by
    /// `current_file` ([`ModuleFiles`]).
    fn in_module(&self, name: &str, module: &str, current_file: &Path) -> Vec<usize> {
        let Some(indices) = self.by_name.get(name) else {
            return Vec::new();
        };
        let files = ModuleFiles::of(module, current_file);
        indices
            .iter()
            .copied()
            .filter(|&idx| {
                self.entries
                    .get(idx)
                    .is_some_and(|entry| files.hold(&entry.file_path))
            })
            .collect()
    }

    /// The import of `file`, of `language`, that binds `name`
    /// ([`ImportInfo::bound_name`]).
    pub(crate) fn binding_import(
        &self,
        file: &Path,
        language: Option<&str>,
        name: &str,
    ) -> Option<&ImportInfo> {
        let language = language.or_else(|| {
            let &first = self.by_file.get(file)?.first()?;
            Some(self.entries.get(first)?.language.as_str())
        });
        self.imports
            .get(file)?
            .iter()
            .find(|import| import.bound_name(language.unwrap_or_default()) == Some(name))
    }

    /// Resolve a symbol considering imports and local scope.
    ///
    /// Resolution order (most-specific first):
    /// 1. Same file (local definitions)
    /// 2. Explicitly imported symbol — resolved to the `source_module` first,
    ///    then globally if no module-local match exists.
    /// 3. Project-wide, the caller's language and nearest directories first.
    /// 4. Language external symbols / common built-ins.
    ///
    /// When several definitions tie at the first step that finds any, the
    /// result is [`SymbolResolution::Ambiguous`] with at most `fanout` of them
    /// (at least one), ordered by file path, start line and entity id. Any
    /// kind of definition fits; for a name in a type position use
    /// [`Self::resolve_type`].
    #[must_use]
    pub fn resolve_symbol(
        &self,
        name: &str,
        current_file: &Path,
        fanout: usize,
    ) -> SymbolResolution {
        self.resolve(
            name,
            current_file,
            None,
            Reference::Name,
            CallScope::Any,
            fanout,
        )
    }

    /// [`Self::resolve_symbol`] for a reference made in `language`, which the
    /// project-wide step ranks first, whatever else the table holds of
    /// `current_file`.
    #[must_use]
    pub fn resolve_symbol_in(
        &self,
        name: &str,
        current_file: &Path,
        language: &str,
        fanout: usize,
    ) -> SymbolResolution {
        self.resolve(
            name,
            current_file,
            Some(language),
            Reference::Name,
            CallScope::Any,
            fanout,
        )
    }

    /// [`Self::resolve_symbol_in`] for a call in `scope` (see [`CallScope`]):
    /// at each step a member of the type its qualifier names ranks above any
    /// other definition of the name, so `self.total()` finds the caller's
    /// own, not whichever is nearest; and through a path, only what the path
    /// names is one, so `Order::new` finds the `Order`'s and `Vec::new` none.
    /// Of several, those that take what is `given`.
    #[must_use]
    pub fn resolve_call_in(
        &self,
        name: &str,
        scope: CallScope<'_>,
        current_file: &Path,
        language: &str,
        given: Given<'_>,
        fanout: usize,
    ) -> SymbolResolution {
        self.resolve(
            name,
            current_file,
            Some(language),
            Reference::Call(given),
            scope,
            fanout,
        )
    }

    /// The definitions of `name` that are members of the type `owner`, at most
    /// `fanout`: of those that `fit`, the nearest to `near`, the file that
    /// defines the type. `None` when it has none.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn resolve_member(
        &self,
        name: &str,
        owner: &str,
        near: &Path,
        language: &str,
        fits: impl Fn(&SymbolEntry) -> bool,
        given: Given<'_>,
        fanout: usize,
    ) -> Option<SymbolResolution> {
        let family = language_family(language);
        let members: Vec<usize> = self
            .by_name
            .get(name)?
            .iter()
            .copied()
            .filter(|&idx| {
                self.entries.get(idx).is_some_and(|entry| {
                    entry.owner.as_deref() == Some(owner)
                        && language_family(&entry.language) == family
                        && fits(entry)
                })
            })
            .collect();
        SymbolResolution::of_candidates(self.best_candidates(
            &members,
            near,
            Some(language),
            Reference::Call(given),
            CallScope::Any,
            fanout.max(1),
        ))
    }

    /// Whether `file`, in C or a language like it, includes `other`, by its name.
    fn includes(&self, file: &Path, other: &Path) -> bool {
        self.imports_of(file)
            .iter()
            .any(|import| Path::new(&import.source_module).file_name() == other.file_name())
    }

    /// Whether `file`, in C or a language like it, includes the header of a file
    /// that defines `name`, or that file: `poller.h` of `poller.c`.
    pub(crate) fn includes_header_of(&self, file: &Path, name: &str) -> bool {
        self.by_name.get(name).is_some_and(|indices| {
            indices
                .iter()
                .filter_map(|&idx| self.entries.get(idx))
                .any(|entry| {
                    self.imports_of(file).iter().any(|import| {
                        Path::new(&import.source_module).file_stem() == entry.file_path.file_stem()
                    })
                })
        })
    }

    /// Whether `file` defines anything called `name`, as far as read.
    pub(crate) fn defines(&self, name: &str, file: &Path) -> bool {
        self.by_name.get(name).is_some_and(|indices| {
            indices
                .iter()
                .filter_map(|&idx| self.entries.get(idx))
                .any(|entry| entry.file_path == file)
        })
    }

    /// Whether `file`, in `language`, defines what a bare `name` in it may be of:
    /// a member only where the code of a type names its members so.
    pub(crate) fn sees(&self, name: &str, file: &Path, language: &str) -> bool {
        self.by_name.get(name).is_some_and(|indices| {
            indices
                .iter()
                .filter_map(|&idx| self.entries.get(idx))
                .any(|entry| {
                    entry.file_path == file
                        && (entry.owner.is_none() || calls_own_members(language))
                })
        })
    }

    /// The definitions of the type `name` in `file`, at most `fanout`: of
    /// several, those `within` a type, or in none. `None` when it has none.
    pub(crate) fn resolve_type_of(
        &self,
        name: &str,
        file: &Path,
        within: Option<&str>,
        fanout: usize,
    ) -> Option<SymbolResolution> {
        let mut types: Vec<usize> = self
            .by_name
            .get(name)?
            .iter()
            .copied()
            .filter(|&idx| {
                self.entries.get(idx).is_some_and(|entry| {
                    entry.file_path == file && names_type(&entry.entity_type, &entry.language)
                })
            })
            .collect();
        let is_there = |idx: &usize| {
            self.entries
                .get(*idx)
                .is_some_and(|entry| entry.within.as_deref() == within)
        };
        if types.iter().any(is_there) {
            types.retain(is_there);
        }
        SymbolResolution::of_candidates(self.best_candidates(
            &types,
            file,
            None,
            Reference::Type,
            CallScope::Any,
            fanout.max(1),
        ))
    }

    /// The constructors of the type `name` of `file`, `within` another type or
    /// in none, that take what a call has `given`, or the type itself, at most
    /// `fanout`.
    pub(crate) fn resolve_made(
        &self,
        name: &str,
        file: &Path,
        within: Option<&str>,
        given: Given<'_>,
        fanout: usize,
    ) -> Option<SymbolResolution> {
        let mut made: Vec<usize> = self
            .by_name
            .get(name)?
            .iter()
            .copied()
            .filter(|&idx| {
                self.entries.get(idx).is_some_and(|entry| {
                    entry.file_path == file
                        && (is_type_definition(&entry.entity_type)
                            || entry.owner.as_deref() == Some(name))
                })
            })
            .collect();
        let is_object = |idx: &usize| self.entries.get(*idx).is_some_and(|entry| entry.is_object);
        if !made.iter().all(is_object) {
            made.retain(|idx| !is_object(idx));
        }
        let is_there = |idx: &usize| {
            self.entries.get(*idx).is_some_and(|entry| {
                is_type_definition(&entry.entity_type) && entry.within.as_deref() == within
            })
        };
        // Of several types of the name, whose constructor one is is not told.
        if made.iter().filter(|idx| is_there(idx)).count() == 1
            && made
                .iter()
                .filter(|idx| {
                    self.entries
                        .get(**idx)
                        .is_some_and(|entry| is_type_definition(&entry.entity_type))
                })
                .count()
                > 1
        {
            made.retain(is_there);
        }
        SymbolResolution::of_candidates(self.best_candidates(
            &made,
            file,
            None,
            Reference::Call(given),
            CallScope::Any,
            fanout.max(1),
        ))
    }

    /// The definitions of `name` in `file` that are members of no type, at most
    /// `fanout`: only values if `is_value`.
    pub(crate) fn resolve_free(
        &self,
        name: &str,
        file: &Path,
        is_value: bool,
        fanout: usize,
    ) -> SymbolResolution {
        let free: Vec<usize> = self
            .by_name
            .get(name)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .copied()
            .filter(|&idx| {
                self.entries.get(idx).is_some_and(|entry| {
                    entry.file_path == file
                        && entry.owner.is_none()
                        && !matches!(entry.entity_type.as_str(), "module" | "namespace")
                })
            })
            .collect();
        SymbolResolution::of_candidates(self.best_candidates(
            &free,
            file,
            None,
            if is_value {
                Reference::Value
            } else {
                Reference::Type
            },
            CallScope::Any,
            fanout.max(1),
        ))
        .unwrap_or(SymbolResolution::Unresolved)
    }

    /// The definitions of `name` that start on the `lines` of `file`, as
    /// [`Taken::At`] has them, that a reference `given` this may be of; only
    /// types when it names one.
    pub(crate) fn resolve_at(
        &self,
        name: &str,
        lines: &str,
        file: &Path,
        given: Option<Given<'_>>,
        fanout: usize,
    ) -> SymbolResolution {
        let indices: Vec<usize> = self
            .by_name
            .get(name)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .copied()
            .filter(|&idx| {
                self.entries.get(idx).is_some_and(|entry| {
                    entry.file_path == file
                        && !matches!(entry.entity_type.as_str(), "module" | "namespace")
                        && (given.is_some() || names_type(&entry.entity_type, &entry.language))
                        && lines
                            .split(',')
                            .any(|line| line.parse() == Ok(entry.start_line))
                })
            })
            .collect();
        SymbolResolution::of_candidates(self.best_candidates(
            &indices,
            file,
            None,
            given.map_or(Reference::Type, Reference::Call),
            CallScope::Any,
            fanout.max(1),
        ))
        .unwrap_or(SymbolResolution::Unresolved)
    }

    /// The module of the last name `name` that `module`, imported by `file`,
    /// names in full.
    pub(crate) fn resolve_module(
        &self,
        name: &str,
        module: &str,
        file: &Path,
    ) -> Option<SymbolResolution> {
        let files = ModuleFiles::of(module, file);
        let mut modules: Vec<&SymbolEntry> = self
            .by_name
            .get(name)?
            .iter()
            .filter_map(|&idx| self.entries.get(idx))
            .filter(|entry| {
                entry.entity_type == "module"
                    && entry.file_path != file
                    && files.is(module, &entry.file_path)
            })
            .collect();
        // One found from a folder around the importing file, or its `src`,
        // before one that only ends in the module's path: `import shop` is of
        // `src/shop`, not of `tests/data/other/shop.py`.
        let parts = module.split('.').filter(|part| !part.is_empty()).count();
        let near = |entry: &&SymbolEntry| {
            let is_package = entry
                .file_path
                .file_stem()
                .is_some_and(|stem| stem == "__init__");
            let root = entry
                .file_path
                .ancestors()
                .nth(parts + usize::from(is_package));
            let is_around = root.is_some_and(|root| {
                file.starts_with(root)
                    || (root.ends_with("src") || root.ends_with("lib"))
                        && root.parent().is_some_and(|around| file.starts_with(around))
            });
            (
                !is_around,
                std::cmp::Reverse(shared_parts(file, &entry.file_path)),
            )
        };
        modules.sort_by(|a, b| near(a).cmp(&near(b)).then(a.file_path.cmp(&b.file_path)));
        modules
            .first()
            .map(|entry| SymbolResolution::Entity(entry.id))
    }

    /// The definitions of `name` that are members of no type in the files a
    /// module is, as `holds` ranks them: how surely an entry is one of them,
    /// the surest first, or that it is none. `None` when nothing says so.
    pub(crate) fn resolve_in_module(
        &self,
        name: &str,
        current_file: &Path,
        language: &str,
        holds: impl Fn(&SymbolEntry) -> Option<u8>,
        given: Given<'_>,
        fanout: usize,
    ) -> Option<SymbolResolution> {
        let family = language_family(language);
        let held: Vec<(u8, usize)> = self
            .by_name
            .get(name)?
            .iter()
            .filter_map(|&idx| {
                let entry = self.entries.get(idx)?;
                let fits = entry.owner.is_none()
                    && language_family(&entry.language) == family
                    && !matches!(entry.entity_type.as_str(), "module" | "namespace");
                Some((fits.then(|| holds(entry)).flatten()?, idx))
            })
            .collect();
        let best = held.iter().map(|(rank, _)| *rank).min()?;
        if best >= crate::graph::typing::ELSEWHERE {
            return None;
        }
        let indices: Vec<usize> = held
            .iter()
            .filter(|(rank, _)| *rank == best)
            .map(|(_, idx)| *idx)
            .collect();
        SymbolResolution::of_candidates(self.best_candidates(
            &indices,
            current_file,
            Some(language),
            Reference::Call(given),
            CallScope::Any,
            fanout,
        ))
    }

    /// The types that have a member called `name`, one a parameter of a
    /// generic function names (`fun <T> T.log()`) among them.
    pub(crate) fn owners_of(&self, name: &str) -> impl Iterator<Item = &str> {
        self.by_name
            .get(name)
            .into_iter()
            .flatten()
            .filter_map(|&idx| self.entries.get(idx)?.owner.as_deref())
    }

    /// [`Self::resolve_call_in`] for a name used as a value, not called — a
    /// constant or property read (`ReeferLimits.MAX_CELSIUS`), a function
    /// passed (`HandleFunc("/x", handleCheckout)`): the constants and
    /// functions among the definitions it resolves to, a member of the type
    /// its qualifier names first.
    #[must_use]
    pub fn resolve_value_in(
        &self,
        name: &str,
        scope: CallScope<'_>,
        current_file: &Path,
        language: &str,
        fanout: usize,
    ) -> SymbolResolution {
        self.resolve(
            name,
            current_file,
            Some(language),
            Reference::Value,
            scope,
            fanout,
        )
    }

    /// [`Self::resolve_symbol`] for a name in a type position (a parameter,
    /// return or field type): at each step a type definition (see
    /// [`is_type_definition`]) ranks above any other definition of the name,
    /// so a constructor named after its class does not tie with the class.
    #[must_use]
    pub fn resolve_type(&self, name: &str, current_file: &Path, fanout: usize) -> SymbolResolution {
        self.resolve(
            name,
            current_file,
            None,
            Reference::Type,
            CallScope::Any,
            fanout,
        )
    }

    /// [`Self::resolve_type`] for a reference made in `language` (see
    /// [`Self::resolve_symbol_in`]).
    #[must_use]
    pub fn resolve_type_in(
        &self,
        name: &str,
        current_file: &Path,
        language: &str,
        fanout: usize,
    ) -> SymbolResolution {
        self.resolve(
            name,
            current_file,
            Some(language),
            Reference::Type,
            CallScope::Any,
            fanout,
        )
    }

    /// The definitions of `name` in `current_file` alone that a call in
    /// `scope` may be of, at most `fanout`, earliest first: where a call to a
    /// common built-in name may link.
    #[must_use]
    pub fn resolve_local(
        &self,
        name: &str,
        scope: CallScope<'_>,
        current_file: &Path,
        language: &str,
        given: Given<'_>,
        fanout: usize,
    ) -> SymbolResolution {
        self.same_file_candidates(
            name,
            current_file,
            Reference::Call(given).within(scope, Some(language)),
            scope,
            fanout.max(1),
        )
        .and_then(SymbolResolution::of_candidates)
        .unwrap_or(SymbolResolution::Unresolved)
    }

    fn resolve(
        &self,
        name: &str,
        current_file: &Path,
        language: Option<&str>,
        reference: Reference<'_>,
        scope: CallScope<'_>,
        fanout: usize,
    ) -> SymbolResolution {
        let cap = fanout.max(1);

        // 0. A value an import binds (`json.dumps`, `fmt.Println`, `api.get`)
        //    is the module's: its definitions of the name, or none the index
        //    holds — never a same-named definition anywhere else. What a call
        //    on it gives (`Command::new("ls").status()`) is too, unless what
        //    is imported is the project's own, whose calls give its other
        //    types (`SearcherBuilder::new().build().search(…)`).
        if let Some(import) = scope
            .head()
            .and_then(|head| self.binding_import(current_file, language, head))
        {
            // A value of the module (`config.DocCutoff`) is any of its
            // definitions of the name, of no type as a package's constant is.
            let ranking = match scope {
                _ if reference.is_value() => CallScope::Any,
                CallScope::Standard { named, head, given } => {
                    CallScope::Receiver { named, head, given }
                }
                other => other,
            };
            let in_module = self.in_module(name, &import.source_module, current_file);
            let found =
                self.best_candidates(&in_module, current_file, None, reference, ranking, cap);
            if let Some(resolution) = SymbolResolution::of_candidates(found) {
                return resolution;
            }
            let imported = import.original_name.as_ref().unwrap_or(&import.local_name);
            if !(scope.is_given() && self.by_name.contains_key(imported)) {
                return SymbolResolution::External {
                    module: import.source_module.clone(),
                    name: name.to_string(),
                };
            }
        }

        let reference = reference.within(scope, language);

        // 1. Same-file definitions win — a locally-defined `foo` shadows any
        //    import or project-wide entity named `foo` — but for a call on a
        //    value or of the caller's own type: the members of that type,
        //    wherever they are, are nearer than another type's in this file.
        let fits = |(found, _): &(Vec<&SymbolEntry>, usize)| {
            found
                .first()
                .is_some_and(|entry| scope.names_owner(entry.owner.as_deref()))
        };
        if let Some(local) = self.same_file_candidates(name, current_file, reference, scope, cap) {
            if matches!(scope, CallScope::Receiver { .. } | CallScope::Own(_)) && !fits(&local) {
                let named =
                    self.project_candidates(name, current_file, language, reference, scope, cap);
                if fits(&named)
                    && let Some(resolution) = SymbolResolution::of_candidates(named)
                {
                    return resolution;
                }
            }
            if let Some(resolution) = SymbolResolution::of_candidates(local) {
                return resolution;
            }
        }

        // 2. Explicitly imported symbol — resolve `from foo import bar` to
        //    `bar` in module `foo` rather than the first `bar` globally.
        if let Some(imports) = self.imports.get(current_file) {
            for import in imports {
                if import.local_name == name {
                    let target_name = import.original_name.as_ref().unwrap_or(&import.local_name);
                    let found = self.find_in_module(
                        target_name,
                        &import.source_module,
                        current_file,
                        reference,
                        scope,
                        cap,
                    );
                    if let Some(resolution) = SymbolResolution::of_candidates(found) {
                        return resolution;
                    }
                    return SymbolResolution::External {
                        module: import.source_module.clone(),
                        name: target_name.to_string(),
                    };
                }
            }
        }

        // 3. Project-wide search with same-language preference.
        if let Some(resolution) = SymbolResolution::of_candidates(self.project_candidates(
            name,
            current_file,
            language,
            reference,
            scope,
            cap,
        )) {
            return resolution;
        }

        // 4. Language-specific external symbols.
        if self.external_symbols.contains_key(name) {
            return SymbolResolution::External {
                module: "__builtin__".to_string(),
                name: name.to_string(),
            };
        }

        // 5. Common built-ins (language-agnostic).
        if is_common_builtin(name) {
            return SymbolResolution::External {
                module: "__builtin__".to_string(),
                name: name.to_string(),
            };
        }

        SymbolResolution::Unresolved
    }

    /// Initialize external symbols for a language.
    pub fn initialize_external_symbols(&mut self, language: &str) {
        let symbols = get_language_external_symbols(language);
        for symbol in symbols {
            self.external_symbols.insert(symbol.name.clone(), symbol);
        }
    }

    /// Get all entries.
    #[must_use]
    pub fn all_entries(&self) -> &[SymbolEntry] {
        &self.entries
    }

    /// Get entries for a specific file.
    #[must_use]
    pub fn entries_for_file(&self, file_path: &Path) -> Vec<&SymbolEntry> {
        self.by_file
            .get(file_path)
            .map(|indices| {
                indices
                    .iter()
                    .filter_map(|&idx| self.entries.get(idx))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Get total entry count.
    #[must_use]
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Check if the table is empty.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Check if a name is a common built-in function across languages.
fn is_common_builtin(name: &str) -> bool {
    let builtins: std::collections::HashSet<&str> = [
        "print",
        "len",
        "range",
        "str",
        "int",
        "float",
        "list",
        "dict",
        "set",
        "tuple",
        "map",
        "filter",
        "zip",
        "enumerate",
        "sum",
        "min",
        "max",
        "abs",
        "round",
        "open",
        "input",
        "isinstance",
        "hasattr",
        "getattr",
        "setattr",
        "console",
        "log",
        "warn",
        "error",
        "JSON",
        "Math",
        "Object",
        "Array",
        "String",
        "Number",
        "Boolean",
        "Date",
        "Promise",
        "setTimeout",
        "setInterval",
        "fetch",
        "require",
        "module",
        "exports",
        "println",
        "eprintln",
        "format",
        "vec",
        "Box",
        "Option",
        "Result",
        "String",
        "Vec",
        "HashMap",
        "BTreeMap",
        "Rc",
        "Arc",
        "fmt",
        "Println",
        "Printf",
        "Sprint",
        "len",
        "cap",
        "make",
        "new",
        "System",
        "out",
        "println",
        "Object",
        "Math",
        "Integer",
        "printf",
        "scanf",
        "malloc",
        "free",
        "sizeof",
        "strlen",
        "strcpy",
        "puts",
        "p",
        "include",
        "extend",
        "echo",
        "isset",
        "unset",
        "array",
        "count",
    ]
    .iter()
    .copied()
    .collect();

    builtins.contains(name)
}

/// Get external symbols for a language.
fn get_language_external_symbols(language: &str) -> Vec<ExternalSymbol> {
    let mut symbols = Vec::new();

    if language.eq_ignore_ascii_case("python") {
        let python_builtins = [
            "print",
            "len",
            "range",
            "str",
            "int",
            "float",
            "list",
            "dict",
            "set",
            "tuple",
            "map",
            "filter",
            "zip",
            "enumerate",
            "sum",
            "min",
            "max",
            "abs",
            "round",
            "open",
            "input",
            "isinstance",
            "hasattr",
            "getattr",
            "setattr",
            "dir",
            "type",
            "id",
            "repr",
            "sorted",
            "reversed",
            "any",
            "all",
            "eval",
            "exec",
            "compile",
        ];
        for name in python_builtins {
            symbols.push(ExternalSymbol {
                name: name.to_string(),
                symbol_type: "builtin_function".to_string(),
                language: "python".to_string(),
                documentation: Some(format!(
                    "https://docs.python.org/3/library/functions.html#{name}"
                )),
            });
        }
    } else if language.eq_ignore_ascii_case("javascript")
        || language.eq_ignore_ascii_case("typescript")
    {
        let js_globals = [
            "console",
            "JSON",
            "Math",
            "Object",
            "Array",
            "String",
            "Number",
            "Boolean",
            "Date",
            "Promise",
            "RegExp",
            "Error",
            "Map",
            "Set",
            "WeakMap",
            "WeakSet",
            "Symbol",
            "Proxy",
            "setTimeout",
            "setInterval",
            "clearTimeout",
            "clearInterval",
            "fetch",
            "alert",
            "confirm",
            "prompt",
            "document",
            "window",
        ];
        for name in js_globals {
            symbols.push(ExternalSymbol {
                name: name.to_string(),
                symbol_type: "global_object".to_string(),
                language: "javascript".to_string(),
                documentation: Some(format!(
                    "https://developer.mozilla.org/en-US/docs/Web/JavaScript/Reference/Global_Objects/{name}"
                )),
            });
        }
    } else if language.eq_ignore_ascii_case("rust") {
        let rust_std = [
            "println",
            "eprintln",
            "format",
            "panic",
            "assert",
            "assert_eq",
            "vec",
            "String",
            "Box",
            "Rc",
            "Arc",
            "Option",
            "Result",
            "Some",
            "None",
            "Ok",
            "Err",
            "Drop",
            "Clone",
            "Copy",
        ];
        for name in rust_std {
            symbols.push(ExternalSymbol {
                name: name.to_string(),
                symbol_type: "std_macro_or_type".to_string(),
                language: "rust".to_string(),
                documentation: Some(format!("https://doc.rust-lang.org/std/?search={name}")),
            });
        }
    }

    symbols
}

/// The file a module named by a relative path is, lexically: `./b.js` or
/// `../api/orders` against the directory of the importing file, `.` and `..`
/// resolved, and Python's `.orders` and `..api.orders` and Dart's
/// `src/orders.dart` as well. `None` for a module named any other way.
fn module_file(module: &str, importing_file: &Path) -> Option<std::path::PathBuf> {
    // Dart's `import 'cart.dart'`.
    let is_beside = module.ends_with(".dart") && !module.contains(':');
    if !(module.starts_with("./") || module.starts_with("../") || is_beside) {
        let path = module.trim_start_matches('.');
        let dots = module.len() - path.len();
        if dots == 0 || path.is_empty() || path.contains('/') {
            return None;
        }
        // `.` is the importing file's package, each further dot a parent.
        let package = (1..dots).try_fold(importing_file.parent()?, |dir, _| dir.parent())?;
        return Some(package.join(path.split('.').collect::<PathBuf>()));
    }
    let mut file = importing_file.parent()?.to_path_buf();
    for part in Path::new(module).components() {
        match part {
            std::path::Component::CurDir => {}
            std::path::Component::ParentDir => {
                file.pop();
            }
            other => file.push(other.as_os_str()),
        }
    }
    Some(file)
}

/// The files that may be the module an import names: for a path next to the
/// importing file (`./b.js`, `../api/orders`), the file the path names, with or
/// without its extension, or its directory's `index`; for Python's `.` and
/// `..`, the files of its package or of the package's parent; for any other, a
/// file or directory named after the module's last segment ([`module_stem`]). A
/// path's last dotted segment is its extension, `js`, which every JavaScript
/// file holds; and a file's path merely holding the segment made `re` and `os`
/// modules of most files.
pub(crate) enum ModuleFiles<'a> {
    /// The file at this path ([`is_the_module_file`]).
    File(PathBuf),
    /// The files of this directory.
    Package(PathBuf),
    /// A file, or the files of a directory, of this name.
    Named(&'a str),
}

impl<'a> ModuleFiles<'a> {
    /// Those of `module`, as `importing_file` names it.
    pub(crate) fn of(module: &'a str, importing_file: &Path) -> Self {
        if let Some(file) = module_file(module, importing_file) {
            return Self::File(file);
        }
        let package = (!module.is_empty() && module.chars().all(|c| c == '.'))
            .then(|| {
                // `.` is the importing file's package, each further dot a parent.
                (1..module.len()).try_fold(importing_file.parent()?, |dir, _| dir.parent())
            })
            .flatten();
        match package {
            Some(directory) => Self::Package(directory.to_path_buf()),
            None => Self::Named(module_stem(module)),
        }
    }

    /// Whether `file` is one of them.
    pub(crate) fn hold(&self, file: &Path) -> bool {
        match self {
            Self::File(module) => is_the_module_file(file, module),
            Self::Package(directory) => file.parent() == Some(directory),
            Self::Named("") => false,
            Self::Named(name) => names_module(file, name) || in_directory_named(file, name),
        }
    }

    /// Whether `file` is the one `module` names in full: `shop/cart.py` for
    /// `shop.cart`, where `admin/cart.py` is only called like it.
    pub(crate) fn is(&self, module: &str, file: &Path) -> bool {
        let is_index = file
            .file_stem()
            .and_then(|stem| stem.to_str())
            .is_some_and(|stem| matches!(stem, "__init__" | "index" | "mod"));
        match self {
            Self::File(module) => is_the_module_file(file, module),
            Self::Package(directory) => is_index && file.parent() == Some(directory),
            Self::Named(_) => {
                let file = if is_index {
                    file.parent().unwrap_or(file).to_path_buf()
                } else {
                    file.with_extension("")
                };
                let mut parts = file.components().rev();
                module
                    .rsplit(['.', ':', '\\', '/'])
                    .filter(|part| !part.is_empty() && !matches!(*part, "crate" | "self" | "super"))
                    .all(|part| {
                        parts
                            .next()
                            .and_then(|of| of.as_os_str().to_str())
                            .is_some_and(|of| same_type_name(of, part))
                    })
            }
        }
    }
}

/// The last segment of a module's name, which names its file or directory:
/// `dispatch` of `app.dispatch` and `.dispatch`, `shipping` of
/// `crate::shipping`, `Models` of `App\\Models`; of a path, its package's name
/// ([`go_package_name`]: `billing` of `github.com/acme/shop/billing`, `shop`
/// of `…/shop/v2`).
fn module_stem(module: &str) -> &str {
    if module.contains('/') {
        return go_package_name(module);
    }
    module
        .rsplit(['.', ':', '\\'])
        .find(|segment| !segment.is_empty())
        .unwrap_or_default()
}

/// Whether `candidate` is the file `module` names: the same path, or the same
/// without the extension the import left off, or the `index` or `__init__` of
/// the directory it names.
pub(crate) fn is_the_module_file(candidate: &Path, module: &Path) -> bool {
    let Some(stem) = candidate.file_stem() else {
        return false;
    };
    let is_named = candidate.file_name() == module.file_name()
        || Some(stem) == module.file_name()
        || (module.extension().is_some() && Some(stem) == module.file_stem());
    (is_named && candidate.parent() == module.parent())
        || ((stem == "index" || stem == "__init__") && candidate.parent() == Some(module))
}

/// Whether a call on a value (`cart.total()`, C's `cart->validate(cart)`) is
/// never one of a function of no type in `language`: such a function is called
/// by its name or through its module. Elsewhere it may be — an extension
/// function (Kotlin, Scala, Dart, Swift), a module's (F#, VB.NET), a method
/// whose class a macro hides from the parser (C++).
pub(crate) fn calls_members_only(language: &str) -> bool {
    matches!(
        language,
        "rust"
            | "c"
            | "objc"
            | "objective_c"
            | "go"
            | "php"
            | "ruby"
            | "python"
            | "java"
            | "c_sharp"
            | "javascript"
            | "typescript"
            | "tsx"
            | "vue"
            | "svelte"
    )
}

/// Whether a type's function is called only on a value or through a path in
/// `language`, never by its name alone.
fn needs_receiver(language: &str) -> bool {
    matches!(
        language,
        "rust" | "go" | "php" | "python" | "javascript" | "typescript" | "tsx" | "vue" | "svelte"
    )
}

/// Whether an unqualified call in a member may be of another member of its
/// type (`pay()` for `this.pay()`) in `language`.
pub(crate) fn calls_own_members(language: &str) -> bool {
    matches!(
        language,
        "java"
            | "c_sharp"
            | "vb_net"
            | "kotlin"
            | "scala"
            | "swift"
            | "dart"
            | "cpp"
            | "cuda"
            | "ruby"
            | "solidity"
    )
}

/// The languages `language`'s code calls directly, named by one of them: a
/// JVM's (Java, Kotlin, Scala), .NET's (C#, F#, VB.NET), C and those built on
/// it (C++, CUDA, Objective-C, and Swift through Objective-C), JavaScript's
/// dialects and the components written in them; any other language alone.
/// One language calls another's code only through a process, a network or a
/// foreign-function declaration of its own, which no name resolves.
#[must_use]
pub fn language_family(language: &str) -> &str {
    match language {
        "java" | "kotlin" | "scala" => "jvm",
        "c_sharp" | "fsharp" | "vb_net" => "dotnet",
        "c" | "cpp" | "cuda" | "objc" | "objective_c" | "swift" => "c",
        "javascript" | "typescript" | "tsx" | "vue" | "svelte" => "javascript",
        other => other,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entities::{Function, SourceLocation};
    use time::OffsetDateTime;
    use uuid::Uuid;

    fn make_function(name: &str, file: &str, return_type: Option<&str>) -> Entity {
        let now = OffsetDateTime::now_utc();
        Entity::Function(Function {
            id: EntityId::from(Uuid::new_v4()),
            name: name.to_string(),
            file_path: file.to_string(),
            body: "def foo(): pass".to_string(),
            location: SourceLocation::new(1, 0, 2, 0),
            language: "python".to_string(),
            parent_function: None,
            parent_class: None,
            parameters: None,
            return_type: return_type.map(|s| s.to_string()),
            modifiers: None,
            access_modifiers: None,
            docstring: None,
            decorators: vec![],
            implements: None,
            created_at: now,
            updated_at: now,
        })
    }

    /// `make_function` in `language`.
    fn in_language(mut entity: Entity, language: &str) -> Entity {
        if let Entity::Function(function) = &mut entity {
            function.language = language.to_string();
        }
        entity
    }

    /// A call resolves to a definition in a language whose code can call the
    /// caller's, and to no other: a shell script's `export_report` is no call
    /// of the Rust function, while Kotlin calls Java's and TypeScript
    /// JavaScript's.
    #[test]
    fn a_call_resolves_within_the_callers_language_family() {
        let mut table = SymbolTable::new();
        for (name, file, language) in [
            ("export_report", "lib/src/report.rs", "rust"),
            ("points_for", "src/Loyalty.java", "java"),
            ("format_cents", "web/money.js", "javascript"),
        ] {
            table.add_entity(&in_language(make_function(name, file, None), language));
        }
        let resolves = |name: &str, file: &str, language: &str| {
            !matches!(
                table.resolve_call_in(
                    name,
                    CallScope::Any,
                    Path::new(file),
                    language,
                    Given::default(),
                    1
                ),
                SymbolResolution::Unresolved | SymbolResolution::External { .. }
            )
        };
        assert!(!resolves("export_report", "scripts/run.sh", "bash"));
        assert!(!resolves("export_report", "tools/report.py", "python"));
        assert!(resolves("export_report", "lib/src/main.rs", "rust"));
        assert!(resolves("points_for", "src/Charge.kt", "kotlin"));
        assert!(!resolves("points_for", "lib/points.dart", "dart"));
        assert!(resolves("format_cents", "web/cart.ts", "typescript"));
        assert!(resolves("format_cents", "web/Cart.vue", "vue"));

        // A function passed as a value is looked for beside the caller only:
        // an argument that is a variable shares its name with functions
        // anywhere.
        table.add_entity(&in_language(
            make_function("handle_checkout", "api/handlers.go", None),
            "go",
        ));
        let passed = |file: &str| {
            !matches!(
                table.resolve_value_in("handle_checkout", CallScope::Any, Path::new(file), "go", 1),
                SymbolResolution::Unresolved | SymbolResolution::External { .. }
            )
        };
        assert!(passed("api/routes.go"));
        assert!(!passed("cmd/main.go"));
    }

    /// `make_function`, defined on `line`.
    fn at_line(mut entity: Entity, line: u32) -> Entity {
        if let Entity::Function(function) = &mut entity {
            function.location = SourceLocation::new(line, 0, line + 1, 0);
        }
        entity
    }

    /// Entries arrive in whatever order parallel parsing finishes. What an
    /// ambiguous name resolves to must not depend on it, and should be the
    /// nearest definitions.
    #[test]
    fn an_ambiguous_name_resolves_the_same_way_in_any_insertion_order() {
        let files = [
            "src/b/util.py",
            "src/a/util.py",
            "lib/util.py",
            "src/a/z/util.py",
        ];
        let entities: Vec<Entity> = files
            .iter()
            .map(|f| make_function("json", f, None))
            .collect();
        let caller = make_function("caller", "src/a/main.py", None);

        let mut resolved = Vec::new();
        for order in [[0, 1, 2, 3], [3, 2, 1, 0], [2, 0, 3, 1]] {
            let mut table = SymbolTable::new();
            table.add_entity(&caller);
            for i in order {
                table.add_entity(&entities[i]);
            }
            match table.resolve_symbol("json", Path::new("src/a/main.py"), 3) {
                SymbolResolution::Ambiguous { ids, total } => resolved.push((ids, total)),
                other => panic!("not ambiguous: {other:?}"),
            }
        }

        assert!(resolved.windows(2).all(|w| w[0] == w[1]), "{resolved:?}");
        // `src/a/util.py` and `src/a/z/util.py` share `src/a` with the caller,
        // more than the others; they tie, in path order.
        assert_eq!(resolved[0], (vec![entities[1].id(), entities[3].id()], 2));
    }

    /// Definitions that tie are ordered by file and line, never by their id
    /// first: the id hashes the absolute path, so it differs between two
    /// checkouts of one tree.
    #[test]
    fn overloads_are_candidates_in_line_order() {
        let first = at_line(make_function("add", "src/calc.py", None), 3);
        let second = at_line(make_function("add", "src/calc.py", None), 10);
        let caller = make_function("caller", "src/main.py", None);
        let mut table = SymbolTable::new();
        table.add_entity(&caller);
        table.add_entity(&second);
        table.add_entity(&first);

        for file in ["src/main.py", "src/calc.py"] {
            match table.resolve_symbol("add", Path::new(file), 3) {
                SymbolResolution::Ambiguous { ids, total } => {
                    assert_eq!(ids, vec![first.id(), second.id()], "from {file}");
                    assert_eq!(total, 2);
                }
                other => panic!("not ambiguous from {file}: {other:?}"),
            }
        }
        // A fan-out of 1 keeps the first and still reports the tie.
        match table.resolve_symbol("add", Path::new("src/main.py"), 1) {
            SymbolResolution::Ambiguous { ids, total } => {
                assert_eq!(ids, vec![first.id()]);
                assert_eq!(total, 2);
            }
            other => panic!("not ambiguous: {other:?}"),
        }
        assert_eq!(table.find_by_name("add").unwrap().id, first.id());
        assert_eq!(
            table
                .find_prefer_local("add", Path::new("src/main.py"))
                .unwrap()
                .id,
            first.id()
        );
    }

    /// A target-only entry is found by every lookup, but its own references
    /// are not resolved: it is not a source.
    #[test]
    fn test_symbol_entry_from_entity() {
        let f = make_function("my_func", "test.py", Some("MyClass"));
        let entry = SymbolEntry::from_entity(&f);
        assert_eq!(entry.name, "my_func");
        assert_eq!(entry.entity_type, "function");
    }

    /// A constant of a type is its member: used through a value named after
    /// the type, it is that type's, not a same-named constant of another type
    /// beside it, and through a value named after no type, none.
    #[test]
    fn a_constant_used_through_its_type_is_the_types() {
        let constant = |owner: &str, file: &str| {
            let now = OffsetDateTime::now_utc();
            Entity::Constant(crate::entities::Constant {
                id: EntityId::from(Uuid::new_v4()),
                name: "MAX_CELSIUS".to_string(),
                file_path: file.to_string(),
                body: "const val MAX_CELSIUS = 25.0".to_string(),
                location: SourceLocation::new(4, 0, 4, 30),
                language: "kotlin".to_string(),
                value: Some("25.0".to_string()),
                constant_type: None,
                parent_class: Some(owner.to_string()),
                docstring: None,
                created_at: now,
                updated_at: now,
            })
        };
        let reefer = constant("ReeferLimits", "reefer/ReeferLimits.kt");
        let other = constant("OtherLimits", "reefer/OtherLimits.kt");
        assert_eq!(
            SymbolEntry::from_entity(&reefer).owner.as_deref(),
            Some("ReeferLimits")
        );
        let mut table = SymbolTable::new();
        table.add_entity(&other);
        table.add_entity(&reefer);
        let through = |qualifier: &str| {
            table
                .resolve_value_in(
                    "MAX_CELSIUS",
                    CallScope::of(Some(qualifier), None, "MAX_CELSIUS", "kotlin"),
                    Path::new("reefer/SetPoint.kt"),
                    "kotlin",
                    3,
                )
                .entity_ids()
                .to_vec()
        };
        assert_eq!(through("ReeferLimits"), [reefer.id()]);
        assert_eq!(through("OtherLimits"), [other.id()]);
        assert!(through("setPoint").is_empty(), "a value of no known type");
    }

    #[test]
    fn test_symbol_table_add_and_resolve() {
        let mut table = SymbolTable::new();
        let f = make_function("helper", "a.py", None);
        table.add_entity(&f);

        let resolved = table.resolve_symbol("helper", Path::new("b.py"), 3);
        assert!(matches!(resolved, SymbolResolution::Entity(_)));
    }

    #[test]
    fn test_symbol_table_local_preference() {
        let mut table = SymbolTable::new();
        let f1 = make_function("foo", "a.py", None);
        let f2 = make_function("foo", "b.py", None);
        table.add_entity(&f1);
        table.add_entity(&f2);

        let resolved = table.resolve_symbol("foo", Path::new("b.py"), 3);
        match resolved {
            SymbolResolution::Entity(id) => {
                let entry = table.get_by_id(id).unwrap();
                assert_eq!(entry.file_path, PathBuf::from("b.py"));
            }
            _ => panic!("Expected Entity resolution"),
        }
    }

    #[test]
    fn test_symbol_table_import_resolution() {
        let mut table = SymbolTable::new();
        let f = make_function("real_name", "lib.py", None);
        table.add_entity(&f);
        table.add_imports(
            Path::new("main.py"),
            vec![ImportInfo {
                local_name: "alias".to_string(),
                source_module: "lib".to_string(),
                original_name: Some("real_name".to_string()),
                is_wildcard: false,
                line: 1,
            }],
        );

        let resolved = table.resolve_symbol("alias", Path::new("main.py"), 3);
        assert!(resolved.is_resolved());
    }

    /// When two files both define `bar`, `from foo import bar` must resolve to
    /// the one in `foo.py`, not the one in `other.py`.
    #[test]
    fn test_symbol_table_import_prefers_source_module() {
        let mut table = SymbolTable::new();
        // Two files both define `bar`
        let foo_bar = make_function("bar", "src/foo.py", None);
        let other_bar = make_function("bar", "src/other.py", None);
        table.add_entity(&foo_bar);
        table.add_entity(&other_bar);

        table.add_imports(
            Path::new("main.py"),
            vec![ImportInfo {
                local_name: "bar".to_string(),
                source_module: "foo".to_string(),
                original_name: None,
                is_wildcard: false,
                line: 1,
            }],
        );

        let resolved = table.resolve_symbol("bar", Path::new("main.py"), 3);
        match resolved {
            SymbolResolution::Entity(id) => {
                let entry = table.get_by_id(id).unwrap();
                assert!(
                    entry.file_path.to_string_lossy().contains("foo"),
                    "Expected resolution to foo.py, got {:?}",
                    entry.file_path
                );
            }
            _ => panic!("Expected Entity resolution, got {resolved:?}"),
        }
    }

    /// A locally-defined symbol must shadow an import with the same name.
    #[test]
    fn test_symbol_table_local_shadows_import() {
        let mut table = SymbolTable::new();
        let local_foo = make_function("foo", "app.py", None);
        let other_foo = make_function("foo", "lib.py", None);
        table.add_entity(&local_foo);
        table.add_entity(&other_foo);

        table.add_imports(
            Path::new("app.py"),
            vec![ImportInfo {
                local_name: "foo".to_string(),
                source_module: "lib".to_string(),
                original_name: None,
                is_wildcard: false,
                line: 1,
            }],
        );

        // `foo` is defined locally in app.py AND imported from lib — local wins.
        let resolved = table.resolve_symbol("foo", Path::new("app.py"), 3);
        match resolved {
            SymbolResolution::Entity(id) => {
                let entry = table.get_by_id(id).unwrap();
                assert_eq!(
                    entry.file_path,
                    PathBuf::from("app.py"),
                    "Local definition must shadow import"
                );
            }
            _ => panic!("Expected Entity resolution, got {resolved:?}"),
        }
    }

    /// What a reference is taken from is read back as written, and what a call
    /// is made on is never taken for it.
    #[test]
    fn what_is_taken_is_read_back() {
        for taken in [
            Taken::At("3,40"),
            Taken::From("shop.cart"),
            Taken::Module("shop.cart"),
            Taken::Made("Shop::Cart"),
            Taken::Under("\\Shop"),
        ] {
            assert_eq!(Taken::read(&taken.to_string()), Some(taken));
        }
        for value in [
            "new Hono()",
            "at home",
            "under water",
            "cart",
            "Shop::",
            "a + b",
        ] {
            assert_eq!(Taken::read(value), None, "{value}");
        }
    }

    /// A type is made by a constructor of its own, by none of another type of
    /// its name in the file.
    #[test]
    fn a_type_is_made_in_its_own_place() {
        let entry = |line: u32, within: Option<&str>| {
            let mut entry = SymbolEntry::from_entity(&make_function("Row", "rows.py", None));
            entry.id = uuid::Uuid::new_v4();
            entry.entity_type = "class".to_string();
            entry.start_line = line;
            entry.within = within.map(str::to_string);
            entry
        };
        let (free, held) = (entry(1, None), entry(5, Some("Cart")));
        let ids = (free.id, held.id);
        let mut table = SymbolTable::new();
        table.add_entry(free);
        table.add_entry(held);
        let made =
            |within| table.resolve_made("Row", Path::new("rows.py"), within, Given::default(), 3);
        assert_eq!(made(None), Some(SymbolResolution::Entity(ids.0)));
        assert_eq!(made(Some("Cart")), Some(SymbolResolution::Entity(ids.1)));
        let of = |within| table.resolve_type_of("Row", Path::new("rows.py"), within, 3);
        assert_eq!(of(None), Some(SymbolResolution::Entity(ids.0)));
        assert_eq!(of(Some("Cart")), Some(SymbolResolution::Entity(ids.1)));
        // On its lines, whichever it is.
        assert_eq!(
            table.resolve_at("Row", "5", Path::new("rows.py"), None, 3),
            SymbolResolution::Entity(ids.1)
        );
        assert_eq!(
            table.resolve_at("Row", "9", Path::new("rows.py"), None, 3),
            SymbolResolution::Unresolved
        );
    }

    #[test]
    fn test_symbol_table_memory_size() {
        // Sanity check: SymbolEntry should be much smaller than Entity
        let f = make_function("test", "t.py", Some("List[str]"));
        let entry = SymbolEntry::from_entity(&f);
        let entry_size = std::mem::size_of_val(&entry);
        let entity_size = std::mem::size_of_val(&f);
        // SymbolEntry should be significantly smaller (exact sizes vary by
        // platform, but the body string dominates the Entity size).
        assert!(
            entry_size < entity_size,
            "SymbolEntry ({entry_size}) should be smaller than Entity ({entity_size})"
        );
    }
}
