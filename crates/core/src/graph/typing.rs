//! What a call's receiver is: the steps its file recorded ([`Chain`]) followed
//! through what every file says its names give ([`TypeFact`]).
//!
//! `cart.lines()[0].total()`, with `cart: &Cart`, starts at `Cart`; `Cart`'s
//! `lines` gives `&[Line]`, one of which is a `Line`: the call is of `Line`'s
//! `total`, or of one `Line` has from a trait or a class it extends. It is not
//! of another type's `total`, however near that is.
//!
//! What is not told stays unknown, and is resolved by names as without this
//! module. A type no file of the project defines has none of the project's
//! members, so a call on one is of none of them.

use std::cell::{Cell, RefCell};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use super::places::Places;
use crate::analysis::test_code::is_test_path;
use crate::parser::ImportInfo;
use crate::parser::cross_file::is_common_builtin;
use crate::parser::symbol_table::{
    ModuleFiles, SymbolTable, UNNAMED, is_the_module_file, language_family, same_type_name,
};
use crate::parser::typing::written::{
    self, ANYTHING, ARRAY, CLASS_OF, ENUM, FUNCTION, MAP, SELF, TUPLE, Written,
};
use crate::parser::typing::{ANY_TYPE, Chain, FactKind, Step, TypeFact, UNTOLD};
use crate::utils::paths::shared_parts;

/// How many types, values and aliases one receiver is followed through.
const MAX_STEPS: usize = 64;

/// How many types and aliases a supertype, or what a type parameter is bound
/// to, is followed through, whatever was used up before it: a type's
/// supertypes are the same wherever they are asked for.
const SUPERTYPE_STEPS: usize = 32;

/// How deep in one another supertypes and bounds are followed: a bound may
/// name the type it is of (`T: Into<Self>`), and a type extend one of its own.
const MAX_DEPTH: usize = 4;

/// How many steps in all one receiver is followed through, its types'
/// supertypes with it.
const MAX_WORK: usize = 4096;

/// PHP's namespace of what is in none.
const ROOT: &str = "\\";

/// The name of what a JavaScript module gives without one: `export default`.
const DEFAULT: &str = "default";

/// How [`Types::holds`] ranks a file that a module neither is nor passes on,
/// as far as its name and path tell.
pub(crate) const ELSEWHERE: u8 = 7;

/// How [`Types::holds`] ranks a file whose definitions a module may pass on.
pub(super) const PASSED_ON: u8 = 5;

/// How many supertypes of a type are looked through for a member.
const MAX_SUPERTYPES: usize = 48;

/// A fact with the file that says it.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct StoredFact {
    /// The fact.
    pub fact: TypeFact,
    /// The file that says it, as stored.
    pub file_path: String,
    /// The language it says it in.
    pub language: String,
}

/// A file facts are said in, by its place in [`Facts::files`].
pub(super) type FileId = usize;

#[derive(Debug)]
struct Fact {
    owner: Option<String>,
    kind: FactKind,
    gives: String,
    file: FileId,
}

impl Fact {
    /// The one name that what is said is of, when it says no more: a type's of
    /// an alias, else a function's or a variable's.
    fn names(&self) -> Option<&str> {
        let name = match self.kind {
            FactKind::Alias => self.gives.strip_prefix(':')?,
            _ => self.gives.as_str(),
        };
        let is_name = |c: char| c.is_alphanumeric() || matches!(c, '_' | '$');
        name.chars().all(is_name).then_some(name)
    }
}

/// What the files of a project say their names give, as far as read.
#[derive(Debug, Default)]
pub(super) struct Facts {
    by_name: HashMap<String, Vec<Fact>>,
    /// Which of the facts of [`DEFAULT`] are of a module at each path.
    defaults: HashMap<PathBuf, Vec<usize>>,
    files: Vec<(PathBuf, String)>,
    file_ids: HashMap<String, FileId>,
    /// The names read, whether or not anything is said of them.
    read: HashSet<String>,
    /// The files whose imports were read.
    imports_read: HashSet<FileId>,
    /// What the project's own code is found under, once read.
    places: Option<Places>,
    held: usize,
}

impl Facts {
    /// The place of the file at `path`, in `language`.
    pub(super) fn file(&mut self, path: &str, language: &str) -> FileId {
        if let Some(&id) = self.file_ids.get(path) {
            return id;
        }
        self.files.push((PathBuf::from(path), language.to_string()));
        self.file_ids.insert(path.to_string(), self.files.len() - 1);
        self.files.len() - 1
    }

    /// Add everything said of `names`.
    pub(super) fn add(&mut self, names: &[String], facts: Vec<StoredFact>) {
        self.read.extend(names.iter().cloned());
        self.held += facts.len();
        for stored in facts {
            let file = self.file(&stored.file_path, &stored.language);
            let is_default = stored.fact.name == DEFAULT;
            let of_name = self.by_name.entry(stored.fact.name).or_default();
            of_name.push(Fact {
                owner: stored.fact.owner,
                kind: stored.fact.kind,
                gives: stored.fact.gives,
                file,
            });
            if is_default {
                let at = of_name.len() - 1;
                for module in modules_of(Path::new(&stored.file_path)) {
                    self.defaults.entry(module).or_default().push(at);
                }
            }
        }
    }

    /// Note that the imports of `files` are in the symbol table.
    pub(super) fn add_imports_of<'a>(&mut self, files: impl IntoIterator<Item = &'a str>) {
        for file in files {
            if let Some(&id) = self.file_ids.get(file) {
                self.imports_read.insert(id);
            }
        }
    }

    /// None of what was read but the project's places, which every chunk of
    /// its sources asks for.
    pub(super) fn emptied(self) -> Self {
        Self {
            places: self.places,
            ..Self::default()
        }
    }

    /// Whether the project's places were read.
    pub(super) fn has_places(&self) -> bool {
        self.places.is_some()
    }

    /// Set the project's places.
    pub(super) fn set_places(&mut self, places: Places) {
        self.places = Some(places);
    }

    /// Whether what is said of `name` was read.
    pub(super) fn has_read(&self, name: &str) -> bool {
        self.read.contains(name)
    }

    /// The place of the file at `path`, if a fact or a reference is in it.
    fn id_of(&self, path: &Path) -> Option<FileId> {
        self.file_ids.get(path.to_str()?).copied()
    }

    /// The stored path of the file `id`.
    pub(super) fn path(&self, id: FileId) -> &Path {
        &self.files[id].0
    }

    /// How many facts are held.
    pub(super) fn len(&self) -> usize {
        self.held
    }
}

/// A type a value is of.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) struct Type {
    /// Its name.
    pub(super) name: String,
    args: Vec<Value>,
    /// The file that defines it; `None` for one no file of the project does.
    pub(super) home: Option<FileId>,
    /// Whether it is taken from a module of the project's that no file is seen
    /// to define it in: what it has is not told, unlike a library's type's.
    pub(super) is_lost: bool,
}

impl Type {
    /// The type `name` that `home` defines.
    fn at(name: &str, args: Vec<Value>, home: FileId) -> Self {
        Self {
            name: name.to_string(),
            args,
            home: Some(home),
            is_lost: false,
        }
    }

    /// The type `name`, which no file of the project defines.
    pub(super) fn outside(name: &str, args: Vec<Value>) -> Self {
        Self {
            name: name.to_string(),
            args,
            home: None,
            is_lost: false,
        }
    }
}

/// Why a type has no definition among the project's files.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Missing {
    /// It is a library's, the language's, or a type parameter.
    Outside,
    /// A module of the project's gives it, and no file is seen to define it.
    Lost,
}

/// What a chain comes to.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub(super) enum Value {
    /// Nothing the project's files tell.
    Unknown,
    /// Something of a type outside the project, whose members are outside too.
    Outside,
    /// A value of this type.
    Of(Type),
    /// The type itself: `Cart` in `Cart.create()`.
    Itself(Type),
    /// A value of this type as its supertypes have it: `super`.
    Above(Type),
    /// The module of this name, as the file `.1` calls it.
    Module(String, FileId),
}

/// What a call or a use is made on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum Receiver {
    /// Nothing the files tell: its name alone has to say.
    Unknown,
    /// Something no member of the project's is a member of.
    Outside,
    /// The module of this name, as the file `.1` calls it.
    Module(Arc<str>, FileId),
    /// A value of the first of these types; the others are those it extends or
    /// implements, the nearest first.
    Of(Arc<Vec<Type>>),
    /// The type a name is of: the one `.0` that the file `.1` defines, in the
    /// type `.2`, if it is written in one.
    Itself(Arc<str>, FileId, Option<Arc<str>>),
}

/// Where a name is written: in which file, in a member of which type, and what
/// the type's parameters stand for there.
#[derive(Debug, Clone)]
struct Place<'a> {
    file: FileId,
    owner: Option<&'a str>,
    parameters: Vec<(String, Value)>,
}

/// Follows chains through [`Facts`], noting the names it lacks.
pub(super) struct Types<'a> {
    /// Whether what a type extends is being asked for to tell what it sees.
    climbs: Cell<bool>,
    facts: &'a Facts,
    table: &'a SymbolTable,
    /// The names nothing was read of yet.
    wanted: RefCell<HashSet<String>>,
    /// The files whose imports were not read yet.
    wanted_imports: RefCell<HashSet<FileId>>,
    /// Whether the project's places were asked for and not read yet.
    wanted_places: Cell<bool>,
    /// The names whose definitions were asked for and not read yet.
    wanted_definitions: RefCell<HashSet<String>>,
    /// Every name asked for, a place's as [`place_key`] has it.
    asked: RefCell<HashSet<String>>,
    /// How many supertypes and bounds are being followed ([`MAX_DEPTH`]).
    depth: Cell<usize>,
    /// The deepest `depth` has been since the last [`Self::lineage`] began.
    deepest: Cell<usize>,
    /// The steps made for one receiver ([`MAX_WORK`]).
    work: Cell<usize>,
    /// How often something was not followed to its end: for want of facts, or
    /// at one of the limits.
    unfinished: Cell<usize>,
    /// The types that types are, as asked with and without [`Self::climbs`].
    lineages: [RefCell<HashMap<Type, Lineage>>; 2],
    /// The files that define a type of each name, per family of languages.
    homes: RefCell<HashMap<String, Vec<(&'a str, Homes<'a>)>>>,
}

/// The files that define a type of one name, each with the types it defines
/// one in.
type Homes<'a> = Arc<Vec<(FileId, Vec<Option<&'a str>>)>>;

/// What [`Types::lineage`] found, and what it took: it is found again without
/// following anything, but counts, and asks for its names, as if it were.
struct Lineage {
    types: Arc<Vec<Type>>,
    asked: Vec<String>,
    /// The steps it was followed through.
    work: usize,
    /// How much deeper than it was asked for something was followed.
    deep: usize,
}

/// The plain value that the member `name` of any type outside the project
/// gives, as every library names it: a length, a test, a number's own value.
fn plain_given(name: &str) -> Option<Value> {
    let ty = match name {
        "size" | "length" | "Length" | "Count" | "indexOf" | "IndexOf" | "lastIndexOf"
        | "LastIndexOf" | "intValue" | "compareTo" | "CompareTo" | "ordinal" => "Int",
        "longValue" => "Long",
        "shortValue" => "Short",
        "byteValue" => "Byte",
        "floatValue" => "Float",
        "doubleValue" => "Double",
        "isEmpty" | "IsEmpty" | "startsWith" | "StartsWith" | "endsWith" | "EndsWith"
        | "hasNext" | "containsKey" | "ContainsKey" | "equalsIgnoreCase" | "booleanValue" => {
            "Boolean"
        }
        "substring" | "Substring" | "toLowerCase" | "toUpperCase" | "ToLower" | "ToUpper" => {
            "String"
        }
        _ => return None,
    };
    Some(Value::Of(Type::outside(ty, Vec::new())))
}

/// Whether `ty`, a type of .NET's, has the method `name` itself, which an
/// extension of that name never replaces: a project may have one for the
/// versions of .NET without it.
fn has_itself(ty: &Type, name: &str) -> bool {
    /// What every collection has that can be changed.
    const COLLECTION: &[&str] = &[
        "Add",
        "Clear",
        "Contains",
        "ContainsKey",
        "CopyTo",
        "IndexOf",
        "Insert",
        "Remove",
        "RemoveAt",
        "TryGetValue",
    ];
    if ty.home.is_some() {
        return false;
    }
    let own: &[&str] = match ty.name.as_str() {
        "String" => &[
            "CompareTo",
            "Contains",
            "EndsWith",
            "IndexOf",
            "LastIndexOf",
            "PadLeft",
            "PadRight",
            "Replace",
            "Split",
            "StartsWith",
            "Substring",
            "ToCharArray",
            "ToLower",
            "ToLowerInvariant",
            "ToUpper",
            "ToUpperInvariant",
            "Trim",
            "TrimEnd",
            "TrimStart",
        ],
        "Type" => &[
            "GetConstructor",
            "GetConstructors",
            "GetElementType",
            "GetField",
            "GetFields",
            "GetGenericArguments",
            "GetGenericTypeDefinition",
            "GetInterface",
            "GetInterfaces",
            "GetMember",
            "GetMembers",
            "GetMethod",
            "GetMethods",
            "GetProperties",
            "GetProperty",
            "IsAssignableFrom",
            "IsDefined",
            "IsInstanceOfType",
            "IsSubclassOf",
            "MakeGenericType",
        ],
        "List" => &[
            "Add",
            "AddRange",
            "BinarySearch",
            "Clear",
            "Contains",
            "ConvertAll",
            "CopyTo",
            "Exists",
            "Find",
            "FindAll",
            "FindIndex",
            "ForEach",
            "GetRange",
            "IndexOf",
            "Insert",
            "InsertRange",
            "Remove",
            "RemoveAll",
            "RemoveAt",
            "RemoveRange",
            "Reverse",
            "Sort",
            "ToArray",
            "TrueForAll",
        ],
        "ICollection" | "IList" | "IDictionary" | "Dictionary" | "ISet" | "HashSet"
        | "Collection" | "SortedList" | "SortedDictionary" | "SortedSet" => COLLECTION,
        _ => &[],
    };
    own.contains(&name)
}

/// The type that the method `name`, which values of every type in `language`
/// have, gives.
pub(super) fn universal(name: &str, language: &str) -> Option<&'static str> {
    Some(match (language_family(language), name) {
        ("jvm", "getClass") => "Class",
        ("jvm", "toString") | ("javascript", "toString") | ("dart", "toString") => "String",
        ("jvm", "hashCode") => "Int",
        ("jvm", "equals") => "Boolean",
        ("dotnet", "GetType") => "Type",
        ("dotnet", "ToString") => "String",
        ("dotnet", "GetHashCode") => "Int32",
        ("dotnet", "Equals") => "Boolean",
        ("rust", "to_string") => "String",
        ("ruby", "to_s" | "inspect") => "String",
        _ => return None,
    })
}

/// How a name is written, which tells what it may be of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Naming {
    /// Called: a function or a type.
    Called,
    /// The start of a path: a type or a module.
    Path,
    /// Anything else: a value, a type or a module.
    Value,
}

/// A module that a file imports from, as each file that may hold what it takes
/// is asked about.
pub(super) struct Holding<'a, 'm> {
    module: &'m str,
    /// The language of the importing file.
    language: &'a str,
    files: ModuleFiles<'m>,
    /// The folder of the project's package that it is in, and what of the
    /// module is in that.
    package: Option<(&'a Path, &'m str)>,
}

impl Holding<'_, '_> {
    /// How surely what the module gives is defined in `of`, the surest first:
    /// in the module's own file, or in one of its package that it may pass on;
    /// `None` when it is not.
    pub(super) fn of(&self, of: &Path) -> Option<u8> {
        let is = self.files.is(self.module, of);
        // The file a path names is all the files it may be.
        let holds = is || (!matches!(self.files, ModuleFiles::File(_)) && self.files.hold(of));
        if let Some((folder, rest)) = self.package {
            match of.strip_prefix(folder) {
                Ok(within) => {
                    return match self.language {
                        "go" => (within.parent() == Some(Path::new(rest))).then_some(0),
                        "dart" if within == Path::new("lib").join(rest) => Some(0),
                        _ if holds && !rest.is_empty() => Some(u8::from(!is)),
                        _ => Some(if is_beside_code(within) { 6 } else { 2 }),
                    };
                }
                Err(_) if self.language == "go" => return None,
                // What a package passes on of another of the project's.
                Err(_) => {}
            }
        }
        Some(if is {
            3
        } else if holds {
            4
        } else if passes_on(self.module, of) {
            // One a module passes on: `from shop import Cart`, which
            // `shop/__init__.py` takes from `shop/cart.py`.
            PASSED_ON
        } else {
            ELSEWHERE
        })
    }
}

/// What following receivers asked for.
#[derive(Debug, Default)]
pub(super) struct Wanted {
    /// The names nothing was read of yet.
    pub(super) names: HashSet<String>,
    /// The files whose imports were not read yet.
    pub(super) imports: HashSet<FileId>,
    /// Whether the project's places were not read yet.
    pub(super) places: bool,
    /// The names whose definitions were not read yet.
    pub(super) definitions: HashSet<String>,
    /// Every name asked for, read or not.
    pub(super) asked: HashSet<String>,
}

impl Wanted {
    /// Whether something was asked for that is still to be read.
    pub(super) fn is_missing(&self) -> bool {
        !self.names.is_empty()
            || !self.imports.is_empty()
            || self.places
            || !self.definitions.is_empty()
    }

    /// Add what is to be read of `other`.
    pub(super) fn add_missing(&mut self, other: &mut Self) {
        self.names.extend(other.names.drain());
        self.imports.extend(other.imports.drain());
        self.places |= other.places;
        self.definitions.extend(other.definitions.drain());
    }
}

impl<'a> Types<'a> {
    pub(super) fn new(facts: &'a Facts, table: &'a SymbolTable) -> Self {
        Self {
            facts,
            table,
            wanted: RefCell::default(),
            wanted_imports: RefCell::default(),
            wanted_places: Cell::default(),
            wanted_definitions: RefCell::default(),
            asked: RefCell::default(),
            depth: Cell::default(),
            deepest: Cell::default(),
            work: Cell::default(),
            unfinished: Cell::default(),
            lineages: Default::default(),
            homes: RefCell::default(),
            climbs: Cell::default(),
        }
    }

    /// What was asked for since the last time.
    pub(super) fn take_wanted(&self) -> Wanted {
        Wanted {
            names: self.wanted.take(),
            imports: self.wanted_imports.take(),
            places: self.wanted_places.take(),
            definitions: self.wanted_definitions.take(),
            asked: self.asked.take(),
        }
    }

    /// What `chain`, recorded in `file` in a member of `owner`, comes to.
    /// Without a chain, a value of the member's own type.
    pub(super) fn receiver(
        &self,
        chain: Option<&str>,
        file: FileId,
        owner: Option<&str>,
    ) -> Receiver {
        let place = Place {
            file,
            owner,
            parameters: Vec::new(),
        };
        let mut steps = MAX_STEPS;
        self.work.set(0);
        let value = match chain {
            Some(chain) => match Chain::decode(chain) {
                Some(chain) => self.follow(&chain, &place, &mut steps),
                None => Value::Unknown,
            },
            None => self.own(&place),
        };
        match value {
            Value::Unknown => Receiver::Unknown,
            Value::Module(module, file) => Receiver::Module(module.into(), file),
            Value::Outside => Receiver::Outside,
            Value::Of(ty) | Value::Itself(ty) => Receiver::Of(self.lineage(&ty)),
            Value::Above(ty) => {
                let types = self.lineage(&ty);
                if types.len() < 2 {
                    Receiver::Outside
                } else {
                    Receiver::Of(Arc::new(types[1..].to_vec()))
                }
            }
        }
    }

    /// The type that code in `file`, in a member of `owner`, calls `name`
    /// after `path`: one, of what defines it alone; outside when the project
    /// does not define it.
    pub(super) fn definition(
        &self,
        name: &str,
        path: Option<&str>,
        file: FileId,
        owner: Option<&str>,
    ) -> Receiver {
        let found = match path.map(last_name) {
            // Rust's `Self::Error`, PHP's `static`.
            Some("Self" | "self" | "static") => owner
                .and_then(|owner| {
                    let home = self.type_named(owner, None, file, Some(owner))?.file;
                    self.nested(name, owner, home)
                })
                .map(|fact| (fact, name))
                .ok_or(Missing::Outside),
            _ => self.find_type(name, path, file, owner),
        };
        match found {
            // What `export { Hono as HonoBase }` says is no definition.
            Ok((fact, name))
                if fact.kind == FactKind::Alias
                    && !self.table.defines(name, self.facts.path(fact.file)) =>
            {
                match self.said_by(fact, &mut SUPERTYPE_STEPS.clone()) {
                    Value::Of(Type {
                        name,
                        home: Some(home),
                        ..
                    }) => Receiver::Itself(name.into(), home, None),
                    _ => Receiver::Unknown,
                }
            }
            Ok((fact, name)) => Receiver::Itself(
                name.into(),
                fact.file,
                fact.owner.as_deref().map(Into::into),
            ),
            Err(Missing::Lost) => Receiver::Unknown,
            Err(Missing::Outside) => Receiver::Outside,
        }
    }

    /// The type `name` in one of the types `of`, by the file that defines it
    /// and the type it is in.
    pub(super) fn type_in<'t>(&self, of: &'t [Type], name: &str) -> Option<(FileId, &'t str)> {
        let said = self.said(name);
        of.iter().find_map(|ty| {
            let home = ty.home?;
            said.iter()
                .find(|fact| {
                    fact.kind == FactKind::Type
                        && fact.file == home
                        && fact.owner.as_deref() == Some(ty.name.as_str())
                })
                .map(|_| (home, ty.name.as_str()))
        })
    }

    /// What `file` calls `name` in the namespace `namespace`: a type, or a
    /// function or constant, which PHP looks for in the root when that has
    /// none; outside when the project does not define it.
    pub(super) fn placed(&self, name: &str, namespace: &str, file: FileId) -> Receiver {
        let of = |namespace: &str, of_root: bool| {
            self.nearest_in(namespace, name, file, |fact| match fact.kind {
                FactKind::Type | FactKind::Alias => !of_root,
                FactKind::Function | FactKind::Value => true,
                _ => false,
            })
        };
        let is_built_in = || is_common_builtin(name, self.language(file));
        of(namespace, false)
            .or_else(|| of(ROOT, true).filter(|_| !is_built_in()))
            .map_or(Receiver::Outside, |fact| {
                Receiver::Itself(name.into(), fact.file, None)
            })
    }

    /// The nearest to `file` of what is said of `name` in `namespace` that
    /// `fits`.
    fn nearest_in(
        &self,
        namespace: &str,
        name: &str,
        file: FileId,
        fits: impl Fn(&Fact) -> bool,
    ) -> Option<&'a Fact> {
        let from = self.facts.path(file);
        let language = self.language(file);
        self.said(name)
            .iter()
            .filter(|fact| {
                fact.owner.as_deref() == Some(namespace)
                    && self.language(fact.file) == language
                    && fits(fact)
            })
            .min_by_key(|fact| {
                let of = self.facts.path(fact.file);
                (
                    fact.file != file,
                    std::cmp::Reverse(shared_parts(from, of)),
                    of,
                )
            })
    }

    /// The module `module` that `file` imports `name` from; outside when it is
    /// none of the project's.
    pub(super) fn module(&self, module: &str, name: &str, file: FileId) -> Receiver {
        if self.facts.places.is_none() {
            self.want_places();
        }
        if self.is_outside(module, name, file) {
            Receiver::Outside
        } else {
            Receiver::Module(module.into(), file)
        }
    }

    /// Whether the file at `path` imports what it calls `name` from a module that
    /// is none of the project's.
    pub(super) fn is_from_outside(&self, name: &str, path: &Path) -> bool {
        let Some(file) = self.facts.id_of(path) else {
            return false;
        };
        self.table
            .imports_of(path)
            .iter()
            .find(|import| import.local_name == name)
            .is_some_and(|import| {
                let imported = import.original_name.as_deref().unwrap_or(name);
                self.is_outside(&import.source_module, imported, file)
            })
    }

    /// What the module that the file at `path` imports `name` from calls it, and
    /// where that is defined, when it gives it out under another name
    /// ([`Self::given_out_by`]).
    pub(super) fn given_out(&self, name: &str, path: &Path) -> Option<(&'a str, &'a Path)> {
        let file = self.facts.id_of(path)?;
        if language_family(self.language(file)) != "javascript" {
            return None;
        }
        let import = self.import(file, name)?;
        self.given_out_by(&import.source_module, import.original_name.as_deref(), file)
    }

    /// The definition that the JavaScript module `module`, imported by `file`,
    /// gives as `name` though it calls it otherwise, with its file: `load` of
    /// `export { load as get }` and of `module.exports = { get: load }`; without
    /// a name, or where it has none of that one, what it gives without one:
    /// `Cart` of `export default Cart` and of `module.exports = Cart`. `None`
    /// when it defines the name.
    pub(super) fn given_out_by(
        &self,
        module: &str,
        name: Option<&str>,
        file: FileId,
    ) -> Option<(&'a str, &'a Path)> {
        let ModuleFiles::File(is) = ModuleFiles::of(module, self.facts.path(file)) else {
            return None;
        };
        let its = |fact: &Fact| {
            matches!(fact.kind, FactKind::Alias | FactKind::Value)
                && fact.owner.is_none()
                && is_the_module_file(self.facts.path(fact.file), &is)
        };
        let named = name.and_then(|name| self.nearest(name, file, Some(module), its));
        let fact = named.or_else(|| {
            self.default_of(Some(module), file, |fact| {
                matches!(fact.kind, FactKind::Alias | FactKind::Value)
            })
        })?;
        let there = self.facts.path(fact.file);
        if name.is_some_and(|name| self.table.defines(name, there)) {
            return None;
        }
        let real = fact.names()?;
        self.has_definitions(real).then_some((real, there))
    }

    /// The stored path of the file `id`.
    pub(super) fn path(&self, id: FileId) -> &'a Path {
        self.facts.path(id)
    }

    /// Whether `name` is a field of the first of `types`, or of one it
    /// extends.
    pub(super) fn is_field(&self, name: &str, types: &[Type]) -> bool {
        types.first().is_some_and(|ty| {
            self.said_of_member(ty, name)
                .iter()
                .any(|(fact, _)| fact.kind == FactKind::Value)
        })
    }

    /// The types in which `name` is a function called as a member of a value
    /// of one of `types`: C#'s extension methods.
    pub(super) fn extensions(&self, name: &str, types: &[Type]) -> Vec<(String, FileId)> {
        let mut found = Vec::new();
        if types.iter().any(|ty| has_itself(ty, name)) {
            return found;
        }
        self.work.set(0);
        for fact in self.said(name) {
            if fact.kind != FactKind::Extension {
                continue;
            }
            let place = self.place_of(fact);
            let mut steps = MAX_STEPS;
            let takes = Chain::decode(&fact.gives).map_or(Value::Unknown, |chain| {
                self.follow(&chain, &place, &mut steps)
            });
            let fits = match takes {
                Value::Of(ty) => types.iter().any(|of| {
                    of.name == ty.name
                        // What a type outside the project implements is not
                        // told: a list may be the `IEnumerable<T>` this takes.
                        || (of.home.is_none() && ty.home.is_none() && is_interface(&ty.name))
                }),
                Value::Unknown => true,
                _ => false,
            };
            if fits && let Some(owner) = &fact.owner {
                found.push((owner.clone(), fact.file));
            }
        }
        found
    }

    /// Whether `file`, in `language`, may be where the type `ty` has members:
    /// any file, unless the project has several types of its name. One from
    /// outside the project has what files give it — Rust's `impl Report for
    /// Vec<T>`, Swift's `extension String` — unless the project has a type of
    /// its name, whose members those are.
    pub(super) fn may_extend(&self, ty: &Type, file: &Path, language: &str) -> bool {
        self.extends_in(ty, self.facts.id_of(file), file, language)
    }

    /// [`Self::may_extend`] of a file facts are said in.
    fn has_members_in(&self, ty: &Type, file: FileId) -> bool {
        ty.home == Some(file)
            || self.extends_in(ty, Some(file), self.facts.path(file), self.language(file))
    }

    fn extends_in(&self, ty: &Type, id: Option<FileId>, file: &Path, language: &str) -> bool {
        let family = language_family(language);
        let homes = self.homes_of(&ty.name, family);
        let Some(home) = ty.home else {
            return homes.is_empty();
        };
        if homes.len() < 2 || Some(home) == id {
            return true;
        }
        // The `Item` of `Order` is not that of `Cart`, wherever each is.
        let places = |of: Option<FileId>| {
            homes
                .iter()
                .find(|(home, _)| Some(*home) == of)
                .map_or(&[][..], |(_, places)| places)
        };
        let (mine, theirs) = (places(Some(home)), places(id));
        if !theirs.is_empty() && !theirs.iter().any(|place| mine.contains(place)) {
            return false;
        }
        let same_folder = || self.facts.path(home).parent() == file.parent();
        // Of several types of one name, whose the members in `file` are.
        let near = |home: FileId| {
            let path = self.facts.path(home);
            let is_header = family == "c" && path.file_stem() == file.file_stem();
            (Some(home) == id, is_header, shared_parts(path, file))
        };
        match language {
            // One type, opened wherever something is added to it.
            "ruby" | "swift" | "objc" | "objective_c" => true,
            "python" | "java" | "php" | "javascript" | "typescript" | "tsx" | "vue" | "svelte"
            | "solidity" => false,
            "go" => same_folder(),
            "c_sharp" | "vb_net" if same_folder() => true,
            _ => {
                let mine = near(home);
                homes.iter().all(|(other, _)| near(*other) <= mine)
            }
        }
    }

    /// The files of `family` that define a type `name`, each with the types it
    /// defines one in.
    fn homes_of(&self, name: &str, family: &str) -> Homes<'a> {
        let said = self.said(name);
        if let Some((_, homes)) = self
            .homes
            .borrow()
            .get(name)
            .and_then(|families| families.iter().find(|(of, _)| *of == family))
        {
            return Arc::clone(homes);
        }
        let mut homes: Vec<(FileId, Vec<Option<&'a str>>)> = Vec::new();
        let mut places: HashMap<FileId, usize> = HashMap::new();
        let mut known = "";
        for fact in said.iter().filter(|fact| fact.kind == FactKind::Type) {
            let of = language_family(self.language(fact.file));
            if of != family {
                continue;
            }
            known = of;
            let at = *places.entry(fact.file).or_insert_with(|| {
                homes.push((fact.file, Vec::new()));
                homes.len() - 1
            });
            homes[at].1.push(fact.owner.as_deref());
        }
        let homes = Arc::new(homes);
        if !homes.is_empty() {
            self.homes
                .borrow_mut()
                .entry(name.to_string())
                .or_default()
                .push((known, Arc::clone(&homes)));
        }
        homes
    }

    /// Everything said of `name`.
    fn said(&self, name: &str) -> &'a [Fact] {
        if !self.asked.borrow().contains(name) {
            self.asked.borrow_mut().insert(name.to_string());
        }
        if !self.facts.read.contains(name) {
            self.wanted.borrow_mut().insert(name.to_string());
            self.unfinished.set(self.unfinished.get() + 1);
            return &[];
        }
        self.facts.by_name.get(name).map_or(&[], Vec::as_slice)
    }

    /// Note that the imports of `file` were asked for and not read yet.
    fn want_imports_of(&self, file: FileId) {
        self.wanted_imports.borrow_mut().insert(file);
        self.unfinished.set(self.unfinished.get() + 1);
    }

    /// Whether the definitions of `name` were read, which are asked for if not.
    fn has_definitions(&self, name: &str) -> bool {
        let has = self.table.has_whole(name);
        if !has {
            self.wanted_definitions
                .borrow_mut()
                .insert(name.to_string());
            self.unfinished.set(self.unfinished.get() + 1);
        }
        has
    }

    /// Note that the project's places were asked for and not read yet.
    fn want_places(&self) {
        self.wanted_places.set(true);
        self.unfinished.set(self.unfinished.get() + 1);
    }

    fn language(&self, file: FileId) -> &'a str {
        &self.facts.files[file].1
    }

    fn place_of(&self, fact: &'a Fact) -> Place<'a> {
        Place {
            file: fact.file,
            owner: fact.owner.as_deref(),
            parameters: Vec::new(),
        }
    }

    /// A value of the type the code at `place` is in.
    fn own(&self, place: &Place<'_>) -> Value {
        let Some(owner) = place.owner else {
            return Value::Unknown;
        };
        let defined = self
            .type_named(owner, None, place.file, place.owner)
            .or_else(|| self.nearest(owner, place.file, None, |fact| fact.kind == FactKind::Type));
        // Rust's `impl<M: Matcher> Matcher for &M`.
        if defined.is_none() && is_parameter(owner, self.language(place.file)) {
            return self.bound_of(owner, owner);
        }
        let home = defined.map_or(place.file, |fact| fact.file);
        Value::Of(Type::at(owner, self.parameters_of(owner, home), home))
    }

    /// The parameters of the type `name` that `home` defines, each what it is
    /// bound to: a `Matcher` in `impl<M: Matcher> Core<M>`.
    fn parameters_of(&self, name: &str, home: FileId) -> Vec<Value> {
        self.parameter_names(name, home)
            .iter()
            .map(|parameter| self.bound_of(parameter, name))
            .collect()
    }

    /// What `follow` comes to with steps of its own; `None` when that is
    /// asked for in the course of too many like it.
    fn deeper<T>(&self, follow: impl FnOnce(&mut usize) -> T) -> Option<T> {
        let depth = self.depth.get();
        if depth >= MAX_DEPTH {
            self.unfinished.set(self.unfinished.get() + 1);
            return None;
        }
        self.depth.set(depth + 1);
        self.deepest.set(self.deepest.get().max(depth + 1));
        let value = follow(&mut SUPERTYPE_STEPS.clone());
        self.depth.set(depth);
        Some(value)
    }

    /// What the parameter `name` of the type `owner` is bound to.
    fn bound_of(&self, name: &str, owner: &str) -> Value {
        self.alias_in(name, owner)
            .and_then(|fact| self.deeper(|steps| self.said_by(fact, steps)))
            .unwrap_or(Value::Unknown)
    }

    /// The type the code of the type `owner` calls `name`: a parameter's
    /// bound, an associated type, an alias of its own.
    fn alias_in(&self, name: &str, owner: &str) -> Option<&'a Fact> {
        self.said(name)
            .iter()
            .find(|fact| fact.kind == FactKind::Alias && fact.owner.as_deref() == Some(owner))
    }

    fn parameter_names(&self, name: &str, home: FileId) -> Vec<&'a str> {
        self.said(name)
            .iter()
            .find(|fact| fact.kind == FactKind::Type && fact.file == home && !fact.gives.is_empty())
            .map(|fact| fact.gives.split(',').collect())
            .unwrap_or_default()
    }

    /// `found`, or the other type `name` of the project's that takes `given`
    /// types: .NET's `Collection(Of T)` and `Collection` are two types. `None`
    /// when types are given and none of the project's takes as many.
    fn of_arity(&self, name: &str, given: usize, found: &'a Fact) -> Option<&'a Fact> {
        let language = self.language(found.file);
        let takes = |fact: &Fact| {
            let parameters = self.parameter_names(name, fact.file);
            fact.kind == FactKind::Type
                && language_family(self.language(fact.file)) == "dotnet"
                && parameters.len() == given
        };
        if language_family(language) != "dotnet" || takes(found) {
            return Some(found);
        }
        let other = self.said(name).iter().find(|&fact| takes(fact));
        other.or_else(|| (given == 0).then_some(found))
    }

    /// Follow `chain`, written at `place`.
    fn follow(&self, chain: &Chain, place: &Place<'_>, steps: &mut usize) -> Value {
        let mut value = Value::Unknown;
        let mut lost = false;
        for (at, step) in chain.0.iter().enumerate() {
            if self.work.get() >= MAX_WORK {
                self.unfinished.set(self.unfinished.get() + 1);
                return Value::Unknown;
            }
            if *steps == 0 {
                return Value::Unknown;
            }
            *steps -= 1;
            self.work.set(self.work.get() + 1);
            // What it is asked for as, when what gives it does not tell.
            if let Step::Or(text) = step {
                if lost || matches!(value, Value::Outside) {
                    value = written::read(text, self.language(place.file))
                        .map_or(Value::Unknown, |ty| self.typed(&ty, place, steps));
                }
                lost = value == Value::Unknown;
                continue;
            }
            // Java's `found.getClass()`, VB.NET's `found.GetType`, whatever
            // `found` is.
            if let (Step::Method(name), _) | (Step::Member(name), "vb_net") =
                (step, self.language(place.file))
                && let Some(ty) = universal(name, self.language(place.file))
                && !matches!(&value, Value::Of(ty) | Value::Itself(ty) if ty.home.is_some())
                && self.said(name).is_empty()
            {
                value = Value::Of(Type::outside(ty, Vec::new()));
                lost = false;
                continue;
            }
            if lost {
                continue;
            }
            let next = chain.0.get(at + 1);
            value = match step {
                Step::Typed(text) => written::read(text, self.language(place.file))
                    .map_or(Value::Unknown, |ty| self.typed(&ty, place, steps)),
                Step::Name(name) if next == Some(&Step::Call) => {
                    self.named(name, Naming::Called, place, steps)
                }
                Step::Name(name) => self.named(name, Naming::Value, place, steps),
                Step::Path(name) => self.named(name, Naming::Path, place, steps),
                // `pair.0`.
                Step::Member(name)
                    if matches!(&value, Value::Of(ty) if ty.name == TUPLE)
                        && name.starts_with(|c: char| c.is_ascii_digit()) =>
                {
                    match (value, name.parse::<usize>()) {
                        (Value::Of(ty), Ok(at)) => {
                            ty.args.into_iter().nth(at).unwrap_or(Value::Unknown)
                        }
                        _ => Value::Unknown,
                    }
                }
                Step::Member(name) => self.member(value, name, false, steps),
                Step::Method(name) => self.member(value, name, true, steps),
                Step::Call => match value {
                    Value::Itself(ty) => Value::Of(ty),
                    // Scala's `orders(0)`.
                    Value::Of(ty) if ty.home.is_none() && ty.name != FUNCTION => {
                        self.element(Value::Of(ty), None)
                    }
                    Value::Outside => Value::Outside,
                    _ => Value::Unknown,
                },
                Step::Element => self.element(value, next),
                Step::Unwrapped => unwrapped(value),
                Step::Super => match value {
                    Value::Of(ty) => Value::Above(ty),
                    _ => Value::Unknown,
                },
                Step::Part(part) => match value {
                    Value::Of(ty) if ty.name == TUPLE => {
                        ty.args.get(*part).cloned().unwrap_or(Value::Unknown)
                    }
                    Value::Of(ty) if ty.name == ARRAY => {
                        ty.args.into_iter().next().unwrap_or(Value::Unknown)
                    }
                    // Go's `cart, ok := carts[id]`.
                    value if *part == 0 && self.language(place.file) == "go" => value,
                    // Kotlin's `val (cart, order) = shelf`.
                    Value::Of(ty) if ty.home.is_some() => {
                        self.member(Value::Of(ty), &part.to_string(), false, steps)
                    }
                    _ => Value::Unknown,
                },
                Step::Passed(method, part) => {
                    self.passed(value, method, *part, self.language(place.file), steps)
                }
                Step::Listed => Value::Of(Type::outside(ARRAY, vec![value])),
                Step::Or(_) => value,
            };
            lost = value == Value::Unknown;
        }
        value
    }

    /// A value of the type `written` at `place`.
    fn typed(&self, written: &Written, place: &Place<'_>, steps: &mut usize) -> Value {
        if *steps == 0 {
            return Value::Unknown;
        }
        *steps -= 1;
        if written.name == SELF {
            return self.own(place);
        }
        if written.name == ANYTHING {
            return Value::Outside;
        }
        if written.path.is_none()
            && let Some((_, value)) = place
                .parameters
                .iter()
                .find(|(name, _)| *name == written.name)
        {
            return value.clone();
        }
        // One the type around, or the type it is qualified with, calls so.
        let qualified = match (&written.path, place.owner) {
            (Some(namespace), _) if namespace.starts_with(ROOT) => None,
            (None, Some(owner)) if owner != written.name => self.alias_in(&written.name, owner),
            (Some(path), _) if last_name(path).starts_with(char::is_uppercase) => {
                let of = Written {
                    path: None,
                    name: if last_name(path) == "Self" {
                        SELF.to_string()
                    } else {
                        last_name(path).to_string()
                    },
                    args: Vec::new(),
                };
                match self.typed(&of, place, steps) {
                    Value::Of(ty) => self
                        .lineage(&ty)
                        .iter()
                        .find_map(|ty| self.alias_in(&written.name, &ty.name)),
                    _ => None,
                }
            }
            _ => None,
        };
        if let Some(fact) = qualified {
            return self.said_by(fact, steps);
        }
        let args: Vec<Value> = written
            .args
            .iter()
            .map(|arg| {
                arg.as_ref()
                    .map_or(Value::Unknown, |arg| self.typed(arg, place, steps))
            })
            .collect();
        if written.name == CLASS_OF {
            return match args.into_iter().next() {
                Some(Value::Of(ty)) => Value::Itself(ty),
                _ => Value::Unknown,
            };
        }
        let built_in = matches!(written.name.as_str(), ARRAY | MAP | TUPLE | FUNCTION);
        let defined = if built_in {
            Err(Missing::Outside)
        } else {
            self.find_type(
                &written.name,
                written.path.as_deref(),
                place.file,
                place.owner,
            )
        };
        match defined {
            Ok((fact, _)) if fact.kind == FactKind::Alias => {
                let mut there = self.place_of(fact);
                // `type Lines<T> = Vec<T>`: what the alias is given, by place.
                there.parameters = self
                    .parameter_names(&written.name, fact.file)
                    .iter()
                    .map(|name| (*name).to_string())
                    .zip(args)
                    .collect();
                Chain::decode(&fact.gives)
                    .map_or(Value::Unknown, |chain| self.follow(&chain, &there, steps))
            }
            Ok((fact, name)) => match self.of_arity(name, args.len(), fact) {
                Some(fact) => Value::Of(Type::at(name, args, fact.file)),
                None => Value::Of(Type::outside(name, args)),
            },
            Err(_) if !built_in && is_parameter(&written.name, self.language(place.file)) => {
                Value::Unknown
            }
            Err(missing) => Value::Of(Type {
                is_lost: missing == Missing::Lost,
                ..Type::outside(&written.name, args)
            }),
        }
    }

    /// The import of `file` that binds `name`.
    fn import(&self, file: FileId, name: &str) -> Option<&'a ImportInfo> {
        if !self.facts.imports_read.contains(&file) {
            self.want_imports_of(file);
            return None;
        }
        let (path, language) = &self.facts.files[file];
        self.table.binding_import(path, Some(language), name)
    }

    /// The definition of the type `name`, as `path` qualifies it, in the code
    /// of the type `owner` in `file`.
    fn type_named(
        &self,
        name: &str,
        path: Option<&str>,
        file: FileId,
        owner: Option<&str>,
    ) -> Option<&'a Fact> {
        self.find_type(name, path, file, owner)
            .ok()
            .map(|(fact, _)| fact)
    }

    /// Whether code of the type `owner` in `file` may call `fact`, a type, by
    /// its name alone, which an import binds to one of `module`: not one of a
    /// function, nor one in another type unless that is around it, is one it
    /// extends, or is what an import opens.
    fn sees(&self, fact: &Fact, file: FileId, owner: Option<&str>, module: Option<&str>) -> bool {
        let Some(of) = fact.owner.as_deref() else {
            return true;
        };
        if of == UNNAMED {
            return fact.file == file;
        }
        match module {
            // `import shop.Cart.Item`.
            Some(module) => last_name(module) == of,
            // Rust's are named through the type alone.
            None if self.language(file) == "rust" => false,
            None => self.is_around(of, owner, file) || self.opens(file, Some(of)),
        }
    }

    /// Whether an import of `file` brings in every name of the module or type
    /// `of`; of any, when that is `None`.
    fn opens(&self, file: FileId, of: Option<&str>) -> bool {
        if !self.facts.imports_read.contains(&file) {
            self.want_imports_of(file);
            return false;
        }
        self.table
            .imports_of(self.facts.path(file))
            .iter()
            .any(|import| {
                import.is_wildcard && of.is_none_or(|of| last_name(&import.source_module) == of)
            })
    }

    /// Whether the type `of` is `owner`, or one around it in `file`, or one
    /// that these extend.
    fn is_around(&self, of: &str, owner: Option<&str>, file: FileId) -> bool {
        /// Deeper than types are written in each other.
        const MAX_AROUND: usize = 8;
        let mut around = owner;
        let mut seen = Vec::new();
        while let Some(name) = around.filter(|_| seen.len() < MAX_AROUND) {
            if name == of {
                return true;
            }
            seen.push(name);
            around = self
                .said(name)
                .iter()
                .filter(|fact| fact.kind == FactKind::Type)
                .min_by_key(|fact| fact.file != file)
                .and_then(|fact| fact.owner.as_deref())
                .filter(|around| !seen.contains(around));
        }
        // What a type extends is named from around it alone.
        if self.climbs.replace(true) {
            return false;
        }
        let extends = seen.iter().any(|name| {
            self.lineage(&Type::at(name, Vec::new(), file))
                .iter()
                .any(|ty| ty.name == of)
        });
        self.climbs.set(false);
        extends
    }

    /// The type `name` in the type `outer`, which `home` defines, or in the
    /// nearest that it extends.
    fn nested(&self, name: &str, outer: &str, home: FileId) -> Option<&'a Fact> {
        let said = self.said(name);
        self.lineage(&Type::at(outer, Vec::new(), home))
            .iter()
            .find_map(|ty| {
                said.iter()
                    .filter(|fact| {
                        matches!(fact.kind, FactKind::Type | FactKind::Alias)
                            && fact.owner.as_deref() == Some(ty.name.as_str())
                            && self.has_members_in(ty, fact.file)
                    })
                    .min_by_key(|fact| Some(fact.file) != ty.home)
            })
    }

    /// The type that `path`, in the code of the type `owner` in `file`, ends
    /// in, if it does in one of the project's: `Cart` of `shop.Cart`.
    fn type_of_path(
        &self,
        path: &str,
        file: FileId,
        owner: Option<&str>,
    ) -> Option<(String, FileId)> {
        let last = last_name(path);
        let is_any_case = matches!(self.language(file), "cpp" | "cuda");
        if !(is_any_case || last.starts_with(char::is_uppercase)) || last == "Self" {
            return None;
        }
        let rest = path[..path.len() - last.len()].trim_end_matches(['.', ':', '\\']);
        let rest = Some(rest).filter(|rest| !rest.is_empty());
        let (fact, name) = self.find_type(last, rest, file, owner).ok()?;
        if fact.kind == FactKind::Type {
            return Some((name.to_string(), fact.file));
        }
        match self.deeper(|steps| self.said_by(fact, steps))? {
            Value::Of(ty) => Some((ty.name, ty.home?)),
            _ => None,
        }
    }

    /// As [`Self::type_named`], with the name it is defined under, which an
    /// import may change; or why there is none.
    fn find_type<'n>(
        &self,
        name: &'n str,
        path: Option<&str>,
        file: FileId,
        owner: Option<&str>,
    ) -> Result<(&'a Fact, &'n str), Missing>
    where
        'a: 'n,
    {
        // PHP's `\Shop\Cart`, and the type the code around is of.
        if self.language(file) == "php" {
            let is_type = |fact: &Fact| matches!(fact.kind, FactKind::Type | FactKind::Alias);
            let found = match path {
                Some(namespace) => self.nearest_in(namespace, name, file, is_type),
                None => self
                    .said(name)
                    .iter()
                    .find(|fact| fact.file == file && is_type(fact)),
            };
            return found.map(|fact| (fact, name)).ok_or(Missing::Outside);
        }
        // `Cart.Item`, of a `Cart` of the project's.
        if let Some((outer, home)) = path.and_then(|path| self.type_of_path(path, file, owner)) {
            if let Some(fact) = self.nested(name, &outer, home) {
                return Ok((fact, name));
            }
            // C#'s `Shop.Orders.Cart` may be of a namespace that a type of
            // the project's is called like.
            let is_namespace = self.said(name).iter().any(|fact| {
                fact.owner.is_none()
                    && matches!(fact.kind, FactKind::Type | FactKind::Alias)
                    && self
                        .facts
                        .path(fact.file)
                        .parent()
                        .is_some_and(|folder| folder.iter().any(|part| part == outer.as_str()))
            });
            if !is_namespace {
                return Err(Missing::Outside);
            }
        }
        let head = path.map_or(name, |path| {
            path.split(['.', ':', '\\'])
                .find(|segment| !segment.is_empty())
                .unwrap_or(path)
        });
        let import = self.import(file, head);
        let wanted = match import {
            // `import { Cart as Basket }`.
            Some(import) if path.is_none() => imported_name(import),
            _ => name,
        };
        let language = self.language(file);
        if let Some(path) = path
            && let Some(fact) = self.in_namespace(wanted, path, file)
        {
            return Ok((fact, wanted));
        }
        // Of `use crate::cart;`, `cart::Cart` is in `crate::cart`.
        if let (Some(import), Some(path)) = (import, path)
            && matches!(language, "rust" | "python")
            && let Some(module) = submodule(
                &import.source_module,
                &path.replacen(head, imported_name(import), 1),
                language,
            )
            && let Some(fact) = self.in_module_itself(wanted, &module, file)
        {
            return Ok((fact, wanted));
        }
        let module = match (import, path) {
            (Some(import), _) => Some(import.source_module.as_str()),
            // `crate::cart::Cart`, `grep_regex::RegexMatcher`.
            (None, Some(path)) if language == "rust" => Some(path),
            // The package `parsing` of Scala's `parsing.TokenTests`, Java's
            // `com.acme.Cart`.
            (None, Some(path)) if matches!(language, "java" | "kotlin" | "scala") => Some(path),
            _ => None,
        };
        let is_outside = match (module, path) {
            (Some(module), _) => self.is_outside(module, wanted, file),
            (None, Some(path)) => is_standard(path, language),
            (None, None) => false,
        };
        if is_outside {
            return Err(Missing::Outside);
        }
        let is_type = |fact: &Fact| {
            matches!(fact.kind, FactKind::Type | FactKind::Alias)
                && self.sees(fact, file, owner, module)
        };
        let is_written = import.is_none() && language != "rust";
        self.nearest_or_default(wanted, file, module, is_type)
            .filter(|fact| {
                // A package written out is where its types are.
                let written = module.filter(|_| is_written);
                written.is_none_or(|package| {
                    self.holding(package, file)
                        .of(self.facts.path(fact.file))
                        .is_some_and(|rank| rank < PASSED_ON)
                })
            })
            .map(|fact| (fact, wanted))
            .ok_or(if module.is_some() {
                Missing::Lost
            } else {
                Missing::Outside
            })
    }

    /// The type `name` in a C++ namespace that `path` ends with, nearest to
    /// `file`, of those that files open.
    fn in_namespace(&self, name: &str, path: &str, file: FileId) -> Option<&'a Fact> {
        if !matches!(self.language(file), "cpp" | "cuda") {
            return None;
        }
        let opened: HashSet<FileId> = self
            .said(last_name(path))
            .iter()
            .filter(|fact| fact.kind == FactKind::Module)
            .map(|fact| fact.file)
            .collect();
        if opened.is_empty() {
            return None;
        }
        self.nearest(name, file, None, |fact| {
            matches!(fact.kind, FactKind::Type | FactKind::Alias)
                && fact.owner.is_none()
                && opened.contains(&fact.file)
        })
    }

    /// The type `name` that the file which is the module `module`, as `file`
    /// calls it, defines.
    fn in_module_itself(&self, name: &str, module: &str, file: FileId) -> Option<&'a Fact> {
        let files = ModuleFiles::of(module, self.facts.path(file));
        self.said(name)
            .iter()
            .filter(|fact| {
                matches!(fact.kind, FactKind::Type | FactKind::Alias)
                    && fact.owner.is_none()
                    && language_family(self.language(fact.file))
                        == language_family(self.language(file))
                    && files.is(module, self.facts.path(fact.file))
            })
            .max_by_key(|fact| shared_parts(self.facts.path(file), self.facts.path(fact.file)))
    }

    /// [`Self::nearest`], or what a JavaScript `module` gives without a name
    /// ([`Self::default_of`]) when its own file says nothing of `name`, before
    /// what any other file does.
    fn nearest_or_default(
        &self,
        name: &str,
        file: FileId,
        module: Option<&str>,
        fits: impl Fn(&Fact) -> bool,
    ) -> Option<&'a Fact> {
        let found = self.nearest(name, file, module, &fits);
        let is_its = |fact: &Fact| {
            module.is_none_or(
                |module| match ModuleFiles::of(module, self.facts.path(file)) {
                    ModuleFiles::File(is) => is_the_module_file(self.facts.path(fact.file), &is),
                    _ => true,
                },
            )
        };
        if found.is_some_and(is_its) {
            return found;
        }
        self.default_of(module, file, fits).or(found)
    }

    /// What the JavaScript module `module`, which `file` imports a name from,
    /// gives without a name (`export default`, `module.exports =`) and `fits`,
    /// whatever the import calls it. That is said in the module's own file, or
    /// in the file of a folder that is called like it (`Button/Button.js`), whose
    /// `index` passes it on.
    fn default_of(
        &self,
        module: Option<&str>,
        file: FileId,
        fits: impl Fn(&Fact) -> bool,
    ) -> Option<&'a Fact> {
        let module = module.filter(|_| language_family(self.language(file)) == "javascript")?;
        let ModuleFiles::File(is) = ModuleFiles::of(module, self.facts.path(file)) else {
            return None;
        };
        let all = self.said(DEFAULT);
        // `./cart.js` is `cart.ts` too, and `./cart.min` is `cart.min.js`.
        let bare = is.extension().map(|_| is.with_extension(""));
        let its = [Some(&is), bare.as_ref()]
            .into_iter()
            .flatten()
            .filter_map(|module| self.facts.defaults.get(module))
            .flatten()
            .filter_map(|&at| all.get(at));
        self.nearest_of(its, file, Some(module), |fact| {
            let of = self.facts.path(fact.file);
            let is_its = is_the_module_file(of, &is) || is_called_like_its_folder(of, &is);
            is_its && fits(fact)
        })
    }

    /// The module `module`, as `file` calls it.
    pub(super) fn holding<'m>(&self, module: &'m str, file: FileId) -> Holding<'a, 'm> {
        let (path, language) = &self.facts.files[file];
        if self.facts.places.is_none() {
            self.want_places();
        }
        Holding {
            module,
            language,
            files: ModuleFiles::of(module, path),
            package: self
                .facts
                .places
                .as_ref()
                .and_then(|places| places.package_of(module, language)),
        }
    }

    /// Whether the module `module`, from which `file` imports `name`, is none
    /// of the project's: a standard library's, or one that no folder, file or
    /// package of the project is called after.
    fn is_outside(&self, module: &str, name: &str, file: FileId) -> bool {
        let language = self.language(file);
        if is_standard(module, language) {
            return true;
        }
        let is_place = |place: &str| {
            let place = place_name(place);
            self.asked.borrow_mut().insert(place_key(&place));
            match &self.facts.places {
                Some(places) => places.has(&place),
                None => {
                    self.want_places();
                    true
                }
            }
        };
        match language_family(language) {
            // A package says little of where its files are, but a class of a
            // library's is seldom called as one of the project's.
            "jvm" | "dotnet" => self.said(name).is_empty(),
            "rust" => {
                let head = module.split("::").find(|part| !part.is_empty());
                let Some(head) = head.filter(|head| !matches!(*head, "crate" | "super" | "self"))
                else {
                    return false;
                };
                // `grep_regex`, in the folder `regex`; an enum's variants; a
                // module written in the file.
                !is_place(head)
                    && !head
                        .rsplit_once('_')
                        .is_some_and(|(_, last)| is_place(last))
                    && self.said(head).is_empty()
            }
            "python" => {
                let mut parts = module.split('.');
                let (first, last) = (parts.next(), parts.next_back());
                !module.is_empty()
                    && first.is_some_and(|first| !first.is_empty() && !is_place(first))
                    && !last.is_some_and(is_place)
            }
            "javascript" | "dart" => {
                // `./cart`, and what a build's settings have for a folder.
                if module.is_empty() || module.starts_with(['.', '/', '~', '#']) {
                    return false;
                }
                let module = module
                    .strip_prefix("package:")
                    .unwrap_or(module)
                    .trim_start_matches('@');
                // `@acme/shop/cart`: the package `@acme/shop`, or `cart` in it.
                let package = module
                    .match_indices('/')
                    .nth(1)
                    .map_or(module, |(at, _)| &module[..at]);
                let mut parts = module
                    .split('/')
                    .map(|part| part.split('.').next().unwrap_or(part));
                let (first, last) = (parts.next(), parts.next_back());
                !first.is_some_and(is_place) && !last.is_some_and(is_place) && !is_place(package)
            }
            "go" => {
                let mut parts = module.rsplit('/');
                let last = parts.next().unwrap_or_default();
                // `…/shop/v2`.
                let is_version = last
                    .strip_prefix('v')
                    .is_some_and(|n| n.chars().all(|c| c.is_ascii_digit()) && !n.is_empty());
                let last = if is_version { parts.next() } else { Some(last) };
                !last.is_some_and(is_place)
            }
            _ => false,
        }
    }

    /// The nearest thing said of `name` that `fits`, as code in `file` sees
    /// it: its own file's, what `module` holds when an import binds the name
    /// to it, else what its language lets it see without an import.
    fn nearest(
        &self,
        name: &str,
        file: FileId,
        module: Option<&str>,
        fits: impl Fn(&Fact) -> bool,
    ) -> Option<&'a Fact> {
        self.nearest_of(self.said(name).iter(), file, module, fits)
    }

    /// [`Self::nearest`], of `said`, what is said of the name.
    fn nearest_of(
        &self,
        said: impl Iterator<Item = &'a Fact>,
        file: FileId,
        module: Option<&str>,
        fits: impl Fn(&Fact) -> bool,
    ) -> Option<&'a Fact> {
        let (path, language) = &self.facts.files[file];
        let family = language_family(language);
        let candidates: Vec<&Fact> = said
            .filter(|fact| fits(fact) && language_family(self.language(fact.file)) == family)
            .collect();
        if candidates.is_empty() {
            return None;
        }
        let rank = |fact: &Fact, from: &Path| {
            let of = self.facts.path(fact.file);
            (
                fact.file != file,
                self.language(fact.file) != language,
                std::cmp::Reverse(shared_parts(from, of)),
                of,
            )
        };
        if let Some(module) = module {
            // A relative one says where it is.
            let from = match ModuleFiles::of(module, path) {
                ModuleFiles::File(module) => module,
                _ => path.clone(),
            };
            let holding = self.holding(module, file);
            // `const Cart = require('./cart')` declares a `Cart` here too.
            let is_here = |fact: &Fact| family == "javascript" && fact.file == file;
            let held: Vec<(u8, &Fact)> = candidates
                .into_iter()
                .filter(|fact| !is_here(fact))
                .filter_map(|fact| Some((holding.of(self.facts.path(fact.file))?, fact)))
                .collect();
            let surest = held.iter().map(|(holds, _)| *holds).min()?;
            return held
                .into_iter()
                .filter(|(holds, _)| *holds == surest)
                .map(|(_, fact)| (rank(fact, &from), fact))
                .min_by(|(a, _), (b, _)| a.cmp(b))
                .map(|(_, fact)| fact);
        }
        let has_wildcard = || self.opens(file, None);
        let same_folder = |fact: &&&Fact| self.facts.path(fact.file).parent() == path.parent();
        let sees = |fact: &&&Fact| {
            if fact.file == file {
                return true;
            }
            match language.as_str() {
                // A name is another file's only through an import.
                "javascript" | "typescript" | "tsx" | "vue" | "svelte" => false,
                "python" | "rust" => has_wildcard(),
                "go" => same_folder(fact),
                "java" | "kotlin" => {
                    has_wildcard() || same_package(path, self.facts.path(fact.file))
                }
                "scala" => has_wildcard() || is_in_package(path, self.facts.path(fact.file)),
                _ => true,
            }
        };
        candidates
            .iter()
            .filter(sees)
            .map(|fact| (rank(fact, path), *fact))
            .min_by(|(a, _), (b, _)| a.cmp(b))
            .map(|(_, fact)| fact)
    }

    /// What `name`, written at `place`, stands for.
    fn named(&self, name: &str, as_a: Naming, place: &Place<'_>, steps: &mut usize) -> Value {
        let called = as_a == Naming::Called;
        if name == "self" {
            return self.own(place);
        }
        if name == UNTOLD {
            return Value::Unknown;
        }
        let language = self.language(place.file);
        // PHP's `\Shop\Cart`, `\Shop\load`.
        if let Some((namespace, last)) = name.rsplit_once(ROOT) {
            let namespace = if namespace.is_empty() {
                ROOT
            } else {
                namespace
            };
            return self.named_in(namespace, last, called, place, steps);
        }
        // A member of the type around, named without it.
        if as_a != Naming::Path
            && let Some(owner) = place.owner
            && sees_own_members(language)
            && let Value::Of(ty) = self.own(place)
            && owner != name
        {
            let mut found = self.said_of_member(&ty, name);
            // Objective-C keeps the property `cart` in `_cart`.
            if found.is_empty()
                && matches!(language, "objc" | "objective_c")
                && let Some(property) = name.strip_prefix('_')
            {
                found = self.said_of_member(&ty, property);
            }
            // Ruby, Scala and VB.NET read and call alike: `cart` is what its
            // reader gives.
            if let Some((fact, holder)) = found.iter().find(|(fact, _)| {
                (fact.kind == FactKind::Function) == called
                    || matches!(language, "ruby" | "scala" | "vb_net")
            }) {
                let given = self.given_by(fact, holder, steps);
                return if called { called_value(given) } else { given };
            }
        }
        // What a function passes one given to it is said under its name.
        let (called_name, passed) = match name.split_once('&') {
            Some((name, _)) => (name, true),
            None => (name, false),
        };
        let import = self.import(place.file, called_name);
        let (module, wanted) = match import {
            Some(import) if passed => (Some(import.source_module.as_str()), name),
            Some(import) => (Some(import.source_module.as_str()), imported_name(import)),
            None => (None, name),
        };
        let fits = |fact: &Fact| match fact.kind {
            FactKind::Type | FactKind::Alias => self.sees(fact, place.file, place.owner, module),
            FactKind::Value => fact.owner.is_none() && as_a == Naming::Value,
            FactKind::Function => fact.owner.is_none() && called,
            _ => false,
        };
        let outside = module.is_some_and(|module| self.is_outside(module, wanted, place.file));
        let found = (!outside)
            .then(|| self.nearest_or_default(wanted, place.file, module, fits))
            .flatten()
            .filter(|fact| {
                // A variable is another file's only in its package, or through
                // an import.
                fact.kind != FactKind::Value
                    || fact.file == place.file
                    || module.is_some()
                    || self.facts.path(fact.file).parent() == self.facts.path(place.file).parent()
            });
        // Python's `from . import cli` is the module `cli`, though that has a
        // `cli` of its own.
        let is_submodule = |fact: &Fact| {
            let is_named = |module: &str| {
                self.facts
                    .path(fact.file)
                    .file_stem()
                    .is_some_and(|stem| stem == module)
            };
            language == "python"
                && fact.file != place.file
                && is_named(wanted)
                && module
                    .is_some_and(|module| !is_named(module.rsplit('.').next().unwrap_or_default()))
        };
        if let Some(fact) = found.filter(|fact| !is_submodule(fact)) {
            return match fact.kind {
                FactKind::Type => Value::Itself(Type::at(
                    wanted,
                    self.parameters_of(wanted, fact.file),
                    fact.file,
                )),
                FactKind::Alias => match self.said_by(fact, steps) {
                    Value::Of(ty) => Value::Itself(ty),
                    _ => Value::Unknown,
                },
                _ => match self.said_by(fact, steps) {
                    // What it gives when called, or is: the chain calls it next.
                    value if called => called_value(value),
                    value => value,
                },
            };
        }
        let is_type = wanted.starts_with(char::is_uppercase)
            && !is_parameter(wanted, language)
            && wanted.contains(char::is_lowercase);
        match module {
            Some(module) if !outside => {
                // `import shop.cart`, `use crate::cart`; `import { db }`, of
                // which its module says nothing.
                let module = match import.and_then(|import| import.original_name.as_ref()) {
                    None => Some(module.to_string()),
                    Some(_) => submodule(module, wanted, language),
                };
                module.map_or(Value::Unknown, |module| Value::Module(module, place.file))
            }
            // A path from the crate's root, or from another crate of the
            // project: `crate::cart::load()`.
            None if language == "rust"
                && (matches!(name, "crate" | "super")
                    || name.starts_with(char::is_lowercase)
                        && !self.is_outside(name, name, place.file)) =>
            {
                Value::Module(name.to_string(), place.file)
            }
            // `File.read`, `Math.max`: a type of the language's or a library's.
            _ if is_type => Value::Itself(Type::outside(wanted, Vec::new())),
            Some(_) => Value::Outside,
            None if is_standard(name, language) => Value::Outside,
            // A C++ namespace: `shop::load()`.
            None if matches!(language, "cpp" | "cuda") => {
                Value::Module(name.to_string(), place.file)
            }
            None => Value::Unknown,
        }
    }

    /// What `name`, in PHP's namespace `namespace`, stands for: a type, or a
    /// function when `called`.
    fn named_in(
        &self,
        namespace: &str,
        name: &str,
        called: bool,
        place: &Place<'_>,
        steps: &mut usize,
    ) -> Value {
        if called {
            let function = |namespace: &str| {
                self.nearest_in(namespace, name, place.file, |fact| {
                    fact.kind == FactKind::Function
                })
            };
            return function(namespace)
                .or_else(|| function(ROOT))
                .map_or(Value::Unknown, |fact| {
                    called_value(self.said_by(fact, steps))
                });
        }
        match self.find_type(name, Some(namespace), place.file, place.owner) {
            Ok((fact, _)) if fact.kind == FactKind::Alias => match self.said_by(fact, steps) {
                Value::Of(ty) => Value::Itself(ty),
                _ => Value::Unknown,
            },
            Ok((fact, _)) => Value::Itself(Type::at(name, Vec::new(), fact.file)),
            Err(_) => Value::Itself(Type::outside(name, Vec::new())),
        }
    }

    fn said_by(&self, fact: &'a Fact, steps: &mut usize) -> Value {
        Chain::decode(&fact.gives).map_or(Value::Unknown, |chain| {
            self.follow(&chain, &self.place_of(fact), steps)
        })
    }

    /// What is said of the member `name` of `ty` or of the nearest type it is
    /// also of, with that type.
    fn said_of_member(&self, ty: &Type, name: &str) -> Vec<(&'a Fact, Type)> {
        for holder in self.lineage(ty).iter() {
            let found: Vec<(&Fact, Type)> = self
                .said(name)
                .iter()
                .filter(|fact| {
                    matches!(fact.kind, FactKind::Value | FactKind::Function)
                        && fact.owner.as_deref() == Some(holder.name.as_str())
                        && self.has_members_in(holder, fact.file)
                })
                .map(|fact| (fact, holder.clone()))
                .collect();
            if !found.is_empty() {
                return found;
            }
        }
        Vec::new()
    }

    /// What `fact`, a member of `holder`, gives a value of that type.
    fn given_by(&self, fact: &'a Fact, holder: &Type, steps: &mut usize) -> Value {
        let mut place = self.place_of(fact);
        if let Some(home) = holder.home {
            place.parameters = self
                .parameter_names(&holder.name, home)
                .iter()
                .map(|name| (*name).to_string())
                .zip(holder.args.iter().cloned())
                .collect();
        }
        let given = Chain::decode(&fact.gives)
            .map_or(Value::Unknown, |chain| self.follow(&chain, &place, steps));
        // What gives its own type gives this one: a builder's method, `Self`.
        match given {
            Value::Of(ty) if ty.name == holder.name && ty.home == holder.home => {
                Value::Of(holder.clone())
            }
            given => given,
        }
    }

    /// What `name` is in `namespace`, which .NET code names a namespace by or
    /// its last part: a type in a folder of that name, or a namespace again
    /// when a folder is called so.
    fn in_namespace_of(&self, namespace: &str, name: &str) -> Option<Value> {
        let is_in = |fact: &Fact| {
            fact.kind == FactKind::Type
                && fact.owner.is_none()
                && language_family(self.language(fact.file)) == "dotnet"
                && self
                    .facts
                    .path(fact.file)
                    .parent()
                    .and_then(|folder| folder.file_name())
                    .is_some_and(|folder| folder == namespace)
        };
        let fact = self.said(name).iter().find(|fact| is_in(fact))?;
        Some(Value::Itself(Type::at(
            name,
            self.parameters_of(name, fact.file),
            fact.file,
        )))
    }

    /// The member `name` of `value`, or what it gives when `called`.
    fn member(&self, value: Value, name: &str, called: bool, steps: &mut usize) -> Value {
        let (ty, is_type) = match value {
            Value::Of(ty) => (ty, false),
            Value::Itself(ty) => (ty, true),
            Value::Above(ty) => {
                let above = self.lineage(&ty).get(1).cloned();
                return above.map_or(Value::Unknown, |ty| {
                    self.member(Value::Of(ty), name, called, steps)
                });
            }
            Value::Module(module, file) => {
                return self.of_module(&module, file, name, called, steps);
            }
            Value::Outside => return plain_given(name).unwrap_or(Value::Outside),
            Value::Unknown => return Value::Unknown,
        };
        // A type of its own: `S::Error`, `Cart::value_type`.
        if !called
            && name.starts_with(char::is_uppercase)
            && let Some(fact) = self
                .lineage(&ty)
                .iter()
                .find_map(|ty| self.alias_in(name, &ty.name))
        {
            return match self.said_by(fact, steps) {
                Value::Of(ty) => Value::Itself(ty),
                value => value,
            };
        }
        let said = self.said_of_member(&ty, name);
        // Called or not as it was said, first: a field may hold what is called.
        let is_function = |fact: &Fact| fact.kind == FactKind::Function;
        let mut values = said
            .iter()
            .filter(|(fact, _)| is_function(fact) == called)
            .chain(said.iter().filter(|(fact, _)| is_function(fact) != called))
            .map(|(fact, holder)| self.given_by(fact, holder, steps))
            .filter(|value| *value != Value::Unknown);
        if let Some(value) = values.next() {
            return value;
        }
        if !said.is_empty() {
            return Value::Unknown;
        }
        // An enum's own values: `Status.Paid`.
        if is_type
            && !called
            && ty.home.is_some()
            && self
                .lineage(&ty)
                .iter()
                .any(|above| above.home.is_none() && above.name == ENUM)
        {
            return Value::Of(ty);
        }
        // .NET's `Services.Cart`, a type in a namespace.
        if is_type
            && !called
            && ty.home.is_none()
            && let Some(found) = self.in_namespace_of(&ty.name, name)
        {
            return found;
        }
        // What makes a value of the type itself, or gives back the value.
        let makes = is_type
            && called
            && matches!(
                name,
                "new"
                    | "init"
                    | "alloc"
                    | "allocate"
                    | "default"
                    | "from"
                    | "empty"
                    | "getInstance"
                    | "get_instance"
                    | "shared"
                    | "instance"
            );
        let holds_one = ty.home.is_none() && is_wrapper(&ty.name);
        if makes || (!is_type && called && gives_itself(name) && !holds_one) {
            return Value::Of(ty);
        }
        if let Some(home) = ty.home {
            // A type or a module in this one: `Outer.Inner`, `Shop::Cart`.
            if is_type
                && name.starts_with(char::is_uppercase)
                && let Some(fact) = self
                    .nested(name, &ty.name, home)
                    .filter(|fact| fact.kind == FactKind::Type)
            {
                let inner = Type::at(name, self.parameters_of(name, fact.file), fact.file);
                return if called {
                    Value::Of(inner)
                } else {
                    Value::Itself(inner)
                };
            }
            // Dart's `Cart.empty()` is a constructor when nothing says else.
            if is_type && called && self.language(home) == "dart" {
                return Value::Of(ty);
            }
            // One a type outside holds by extending it: `class Orders extends
            // ArrayList<Order>`.
            let types = self.lineage(&ty);
            let outside = types[1..]
                .iter()
                .find(|ty| ty.home.is_none() && !ty.args.is_empty());
            return outside.map_or(Value::Unknown, |ty| Self::of_outside(ty, name));
        }
        Self::of_outside(&ty, name)
    }

    /// What the module `module`, imported by `file`, gives under `name`.
    fn of_module(
        &self,
        module: &str,
        file: FileId,
        name: &str,
        called: bool,
        steps: &mut usize,
    ) -> Value {
        let found = self.nearest(name, file, Some(module), |fact| {
            fact.owner.is_none()
                && match fact.kind {
                    FactKind::Type | FactKind::Alias => true,
                    FactKind::Value => !called,
                    FactKind::Function => called,
                    _ => false,
                }
        });
        match found {
            Some(fact) if matches!(fact.kind, FactKind::Type) => {
                let ty = Type::at(name, self.parameters_of(name, fact.file), fact.file);
                // `shop.Cart()` makes one.
                if called {
                    Value::Of(ty)
                } else {
                    Value::Itself(ty)
                }
            }
            Some(fact) => self.said_by(fact, steps),
            None if !called && !name.starts_with(char::is_uppercase) => {
                submodule(module, name, self.language(file))
                    .map_or(Value::Unknown, |module| Value::Module(module, file))
            }
            None => Value::Unknown,
        }
    }

    /// What the member `name` of `ty`, a type no file here defines, gives: what
    /// is known of the containers, promises and optionals every language has.
    fn of_outside(ty: &Type, name: &str) -> Value {
        // C#'s `limit.Value`, of an `int? limit`; `Convert.ToInt32(text)`,
        // `value.ToInt32(null)` of an `IConvertible value`.
        if ty.args.is_empty() && matches!(name, "Value" | "GetValueOrDefault") {
            return Value::Of(ty.clone());
        }
        if matches!(ty.name.as_str(), "Convert" | "IConvertible")
            && let Some(to) = name.strip_prefix("To")
        {
            return Value::Of(Type::outside(to, Vec::new()));
        }
        if let Some(plain) = plain_given(name) {
            return plain;
        }
        match Self::held_by(ty, name) {
            // Nothing of the project's in it: nor in anything it gives.
            Value::Unknown
                if !holds_project_types(ty)
                    && !(ty.args.is_empty() && matches!(ty.name.as_str(), ARRAY | MAP)) =>
            {
                Value::Outside
            }
            given => given,
        }
    }

    /// What of `ty` the member `name` of such a container gives.
    fn held_by(ty: &Type, name: &str) -> Value {
        let array = |of: Value| Value::Of(Type::outside(ARRAY, vec![of]));
        let is_map = is_map(ty);
        let (first, last) = (ty.args.first(), ty.args.last());
        let held = if is_map { last } else { first };
        let normal: String = name
            .chars()
            .filter(|c| *c != '_')
            .flat_map(char::to_lowercase)
            .collect();
        match normal.as_str() {
            // Java's `Map.Entry`, C#'s `KeyValuePair`.
            "key" | "getkey" if ty.args.len() == 2 => first.cloned().unwrap_or(Value::Unknown),
            "value" | "getvalue" if ty.args.len() == 2 => last.cloned().unwrap_or(Value::Unknown),
            "keys" | "keyset" => first.cloned().map_or(Value::Unknown, array),
            "values" | "valuecollection" => held.cloned().map_or(Value::Unknown, array),
            "entries" | "items" | "entryset" | "enumerate" | "iter" | "intoiter" | "itermut"
                if is_map =>
            {
                array(Value::Of(Type::outside(TUPLE, ty.args.clone())))
            }
            "entries" | "enumerate" | "withindex" | "indexed" => array(Value::Of(Type::outside(
                TUPLE,
                vec![Value::Outside, held.cloned().unwrap_or(Value::Unknown)],
            ))),
            // `find().unwrap()`, `load().get()`: what is there.
            _ if is_wrapper(&ty.name) && GIVE_ONE.contains(&normal.as_str()) => {
                first.cloned().unwrap_or(Value::Unknown)
            }
            _ if gives_itself(name) || GIVE_THE_SAME.contains(&normal.as_str()) => {
                Value::Of(ty.clone())
            }
            _ if GIVE_ONE.contains(&normal.as_str()) => held.cloned().unwrap_or(Value::Unknown),
            _ => Value::Unknown,
        }
    }

    /// One of what `value` holds.
    fn element(&self, value: Value, next: Option<&Step>) -> Value {
        let ty = match value {
            Value::Of(ty) => ty,
            Value::Outside => return Value::Outside,
            _ => return Value::Unknown,
        };
        let holder = if ty.home.is_some() {
            self.lineage(&ty)[1..]
                .iter()
                .find(|ty| ty.home.is_none() && !ty.args.is_empty())
                .cloned()
        } else {
            Some(ty)
        };
        let Some(ty) = holder else {
            return Value::Unknown;
        };
        if is_map(&ty) {
            // A map's entries are taken apart, one is looked up.
            return if matches!(next, Some(Step::Part(_))) {
                Value::Of(Type {
                    name: TUPLE.to_string(),
                    ..ty
                })
            } else {
                ty.args.into_iter().next_back().unwrap_or(Value::Unknown)
            };
        }
        match ty.args.first() {
            Some(first) => first.clone(),
            None => Value::Unknown,
        }
    }

    /// What `method` of `value` passes a function given to it as its parameter
    /// `part`.
    fn passed(
        &self,
        value: Value,
        method: &str,
        part: usize,
        language: &str,
        steps: &mut usize,
    ) -> Value {
        // One of the project's own that says what it passes.
        if let Value::Of(ty) | Value::Itself(ty) = &value
            && ty.home.is_some()
        {
            let said = self.said_of_member(ty, &format!("{method}&{part}"));
            if let Some(value) = said
                .iter()
                .map(|(fact, holder)| self.given_by(fact, holder, steps))
                .find(|value| *value != Value::Unknown)
            {
                return value;
            }
        }
        // Kotlin's `cart.let { it.total() }`, and as Ruby's `then` and `tap`.
        if let Value::Of(ty) = &value
            && matches!(
                method,
                "let" | "also" | "takeIf" | "takeUnless" | "tap" | "then"
            )
            && part == 0
            && (ty.home.is_some() || method != "then")
        {
            return value;
        }
        let Value::Of(ty) = &value else {
            return match value {
                Value::Outside => Value::Outside,
                _ => Value::Unknown,
            };
        };
        if ty.home.is_none() && !holds_project_types(ty) {
            return if ty.args.is_empty() {
                Value::Unknown
            } else {
                Value::Outside
            };
        }
        let normal = method.to_ascii_lowercase();
        if is_map(ty) {
            return match (language, part) {
                // `prices.forEach((price, id) => …)`: JavaScript has the value
                // first.
                ("javascript" | "typescript" | "tsx" | "vue" | "svelte", 0) | (_, 1) => {
                    ty.args.last().cloned().unwrap_or(Value::Unknown)
                }
                (_, 0) if matches!(language, "java" | "ruby" | "python") => {
                    ty.args.first().cloned().unwrap_or(Value::Unknown)
                }
                _ => Value::Unknown,
            };
        }
        let is_reducer = ["fold", "reduce", "inject", "aggregate"]
            .iter()
            .any(|reducer| normal.starts_with(reducer));
        let compares =
            normal.contains("sort") || normal.starts_with("max") || normal.starts_with("min");
        if (is_reducer && part == 1) || (!is_reducer && (part == 0 || (compares && part == 1))) {
            self.element(value, None)
        } else {
            Value::Unknown
        }
    }

    /// `ty`, then the types it extends or implements, the nearest first.
    fn lineage(&self, ty: &Type) -> Arc<Vec<Type>> {
        let (depth, work) = (self.depth.get(), self.work.get());
        let known = &self.lineages[usize::from(self.climbs.get())];
        if let Some(lineage) = known.borrow().get(ty)
            && depth + lineage.deep <= MAX_DEPTH
            && work + lineage.work < MAX_WORK
        {
            self.work.set(work + lineage.work);
            self.deepest
                .set(self.deepest.get().max(depth + lineage.deep));
            let mut asked = self.asked.borrow_mut();
            for name in &lineage.asked {
                if !asked.contains(name) {
                    asked.insert(name.clone());
                }
            }
            return Arc::clone(&lineage.types);
        }
        let asked = self.asked.take();
        let deepest = self.deepest.replace(depth);
        let unfinished = self.unfinished.get();
        let types = Arc::new(self.followed_lineage(ty));
        let deep = self.deepest.get() - depth;
        self.deepest.set(deepest.max(depth + deep));
        let own = self.asked.replace(asked);
        if self.unfinished.get() == unfinished {
            let lineage = Lineage {
                types: Arc::clone(&types),
                asked: own.iter().cloned().collect(),
                work: self.work.get() - work,
                deep,
            };
            known.borrow_mut().insert(ty.clone(), lineage);
        }
        self.asked.borrow_mut().extend(own);
        types
    }

    /// [`Self::lineage`], followed.
    fn followed_lineage(&self, ty: &Type) -> Vec<Type> {
        let mut types = vec![ty.clone()];
        let mut at = 0;
        while at < types.len() && types.len() < MAX_SUPERTYPES {
            let ty = types[at].clone();
            at += 1;
            for fact in self.said(&ty.name) {
                if fact.kind != FactKind::Supertype || !self.has_members_in(&ty, fact.file) {
                    continue;
                }
                let mut place = Place {
                    file: fact.file,
                    owner: Some(ty.name.as_str()),
                    parameters: Vec::new(),
                };
                if let Some(home) = ty.home {
                    place.parameters = self
                        .parameter_names(&ty.name, home)
                        .iter()
                        .map(|name| (*name).to_string())
                        .zip(ty.args.iter().cloned())
                        .collect();
                }
                let Some(chain) = Chain::decode(&fact.gives) else {
                    continue;
                };
                if let Some(Value::Of(above)) =
                    self.deeper(|steps| self.follow(&chain, &place, steps))
                    && !types
                        .iter()
                        .any(|seen| seen.name == above.name && seen.home == above.home)
                {
                    types.push(above);
                }
            }
        }
        // What every type has: Rust's `impl<T> Report for T`.
        for fact in self.said(ANY_TYPE) {
            if let Some(chain) = Chain::decode(&fact.gives) {
                let place = self.place_of(fact);
                if let Some(Value::Of(above)) =
                    self.deeper(|steps| self.follow(&chain, &place, steps))
                    && above.home.is_some()
                    && !types.contains(&above)
                {
                    types.push(above);
                }
            }
        }
        types
    }
}

/// The name a folder, a file or a package is known by as a place, however an
/// import writes it: `my-cart` is Rust's `my_cart`.
pub(crate) fn place_name(name: &str) -> String {
    name.replace('-', "_").to_lowercase()
}

/// How a place is named among the names a file's receivers were followed by.
pub(crate) fn place_key(place: &str) -> String {
    format!("/{place}")
}

/// How the name a call's path has (`geo` of `geo::area()`) is named among the
/// names a file's receivers were followed by.
pub(crate) fn path_key(name: &str) -> String {
    format!("{name}::")
}

/// Whether the file at `path` in its package is a test's or an example's,
/// which no import of the package gives.
fn is_beside_code(path: &Path) -> bool {
    let first = path.components().next();
    is_test_path(path)
        || first
            .and_then(|first| first.as_os_str().to_str())
            .is_some_and(|first| {
                matches!(
                    first,
                    "example" | "examples" | "bench" | "benches" | "benchmarks" | "docs" | "demo"
                )
            })
}

/// Whether `path` starts in the standard library of `language`.
fn is_standard(path: &str, language: &str) -> bool {
    let head = path
        .split([':', '.', '/', '\\'])
        .find(|part| !part.is_empty())
        .unwrap_or_default();
    match language {
        // A module of the project's own: Python's `.json`.
        _ if path.starts_with('.') => false,
        "rust" => matches!(head, "std" | "core" | "alloc"),
        "java" | "kotlin" | "scala" => matches!(
            head,
            "java" | "javax" | "jakarta" | "kotlin" | "kotlinx" | "scala" | "android" | "androidx"
        ),
        // VB.NET's `IO.File` is `System.IO.File`, whose `System` every project
        // imports.
        "vb_net" => head == "System" || SYSTEM_NAMESPACES.contains(&head),
        "c_sharp" | "fsharp" => head == "System",
        "c" | "cpp" | "cuda" => head == "std",
        "javascript" | "typescript" | "tsx" | "vue" | "svelte" => path.starts_with("node:"),
        "dart" => path.starts_with("dart:"),
        "go" => GO_STANDARD.contains(&head),
        "python" => PYTHON_STANDARD.contains(&head),
        _ => false,
    }
}

/// The namespaces in .NET's `System` that hold most of what code uses.
const SYSTEM_NAMESPACES: &[&str] = &[
    "Collections",
    "ComponentModel",
    "Data",
    "Diagnostics",
    "Drawing",
    "Globalization",
    "IO",
    "Linq",
    "Net",
    "Reflection",
    "Runtime",
    "Security",
    "Text",
    "Threading",
    "Windows",
    "Xml",
];

/// The first parts of the paths of Go's standard packages.
const GO_STANDARD: &[&str] = &[
    "archive",
    "bufio",
    "builtin",
    "bytes",
    "cmp",
    "compress",
    "container",
    "context",
    "crypto",
    "database",
    "debug",
    "embed",
    "encoding",
    "errors",
    "expvar",
    "flag",
    "fmt",
    "go",
    "hash",
    "html",
    "image",
    "index",
    "io",
    "iter",
    "log",
    "maps",
    "math",
    "mime",
    "net",
    "os",
    "path",
    "plugin",
    "reflect",
    "regexp",
    "runtime",
    "slices",
    "sort",
    "strconv",
    "strings",
    "structs",
    "sync",
    "syscall",
    "testing",
    "text",
    "time",
    "unicode",
    "unique",
    "unsafe",
    "weak",
];

/// The modules of Python's standard library most often imported, whose names
/// a project's own files may have too: an import with no dots in front finds
/// these first.
const PYTHON_STANDARD: &[&str] = &[
    "abc",
    "argparse",
    "ast",
    "asyncio",
    "base64",
    "bisect",
    "collections",
    "concurrent",
    "contextlib",
    "copy",
    "csv",
    "dataclasses",
    "datetime",
    "decimal",
    "difflib",
    "enum",
    "errno",
    "fnmatch",
    "functools",
    "gc",
    "getpass",
    "glob",
    "gzip",
    "hashlib",
    "heapq",
    "hmac",
    "html",
    "http",
    "importlib",
    "inspect",
    "io",
    "ipaddress",
    "itertools",
    "json",
    "locale",
    "logging",
    "math",
    "mimetypes",
    "multiprocessing",
    "operator",
    "os",
    "pathlib",
    "pickle",
    "pkgutil",
    "platform",
    "posixpath",
    "pprint",
    "queue",
    "random",
    "re",
    "sched",
    "secrets",
    "select",
    "shlex",
    "shutil",
    "signal",
    "socket",
    "sqlite3",
    "ssl",
    "stat",
    "string",
    "struct",
    "subprocess",
    "sys",
    "sysconfig",
    "tarfile",
    "tempfile",
    "textwrap",
    "threading",
    "time",
    "timeit",
    "traceback",
    "types",
    "typing",
    "unicodedata",
    "unittest",
    "urllib",
    "uuid",
    "warnings",
    "weakref",
    "xml",
    "zipfile",
    "zlib",
    "zoneinfo",
];

/// Whether `name` is one a type's parameter has in `language`: `T`, `K`, `T1`;
/// where they are called so, `TKey`.
pub(super) fn is_parameter(name: &str, language: &str) -> bool {
    let prefixed = matches!(
        language,
        "c_sharp" | "fsharp" | "vb_net" | "javascript" | "typescript" | "tsx" | "vue" | "svelte"
    );
    let mut chars = name.chars();
    match (chars.next(), chars.next(), chars.next()) {
        (Some(first), None, _) => first.is_uppercase(),
        (Some(first), Some(second), None) => first.is_uppercase() && second.is_ascii_digit(),
        (Some('T'), Some(second), Some(third)) => {
            prefixed && second.is_uppercase() && third.is_lowercase()
        }
        _ => false,
    }
}

/// Whether `name` is written as .NET's interfaces are, or is an array.
fn is_interface(name: &str) -> bool {
    let mut chars = name.chars();
    name == ARRAY || (chars.next() == Some('I') && chars.next().is_some_and(char::is_uppercase))
}

/// The module `name` in `module`, as `language` writes it; `None` where a name
/// taken from a module is no module.
pub(super) fn submodule(module: &str, name: &str, language: &str) -> Option<String> {
    let separator = match language {
        "rust" => "::",
        "php" => "\\",
        "python" if module.ends_with('.') => "",
        "python" | "java" | "kotlin" | "scala" | "c_sharp" | "vb_net" | "fsharp" => ".",
        _ => return None,
    };
    Some(format!("{module}{separator}{name}"))
}

/// The name `import` takes from its module, whatever it binds it to.
fn imported_name(import: &ImportInfo) -> &str {
    last_name(import.original_name.as_ref().unwrap_or(&import.local_name))
}

/// The last segment of a name an import binds: `Cart` of `shop.cart.Cart`.
fn last_name(name: &str) -> &str {
    name.rsplit(['.', ':', '\\', '/'])
        .next()
        .filter(|last| !last.is_empty())
        .unwrap_or(name)
}

/// Whether the module `module` may pass on what `file` defines: a folder of
/// the file's path has the name of its first or its last part.
fn passes_on(module: &str, file: &Path) -> bool {
    let parts: Vec<&str> = module
        .split(['.', '/', ':', '\\'])
        .filter(|part| !part.is_empty())
        .collect();
    // `./` and `crate::` are the project's.
    if module.starts_with('.') || matches!(parts.first(), Some(&("crate" | "super" | "self"))) {
        return true;
    }
    let (Some(first), Some(last)) = (parts.first(), parts.last()) else {
        return false;
    };
    file.components().any(|part| {
        part.as_os_str().to_str().is_some_and(|part| {
            let part = part.split('.').next().unwrap_or(part);
            same_type_name(part, last)
                || (same_type_name(part, first)
                    && !matches!(*first, "com" | "org" | "java" | "std"))
                || same_type_name(&part.replace('-', "_"), first)
        })
    })
}

/// Whether two files are of one Java package: in one folder, or in folders
/// that differ only in what is before the package (`src/main/java`,
/// `src/test/java`).
fn same_package(a: &Path, b: &Path) -> bool {
    let (Some(a), Some(b)) = (a.parent(), b.parent()) else {
        return false;
    };
    a == b || package_of(a).is_some_and(|package| Some(package) == package_of(b))
}

/// Whether the file `of` is called like the folder `module` it is in:
/// `Button/Button.js`.
fn is_called_like_its_folder(of: &Path, module: &Path) -> bool {
    of.parent() == Some(module) && of.file_stem() == module.file_name()
}

/// The paths a JavaScript module is imported by when the file `file` is it:
/// without its extension, and its folder's when it is what that stands for.
fn modules_of(file: &Path) -> Vec<PathBuf> {
    let mut modules = vec![file.with_extension("")];
    if let Some(folder) = file.parent()
        && (is_the_module_file(file, folder) || is_called_like_its_folder(file, folder))
    {
        modules.push(folder.to_path_buf());
    }
    modules
}

/// Whether the package of the file `a` is in that of the file `b`, or is it:
/// Scala's `shop.cart` sees what `shop` defines.
fn is_in_package(a: &Path, b: &Path) -> bool {
    let (Some(a), Some(b)) = (a.parent(), b.parent()) else {
        return false;
    };
    a.starts_with(b)
        || matches!((package_of(a), package_of(b)), (Some(a), Some(b)) if a.starts_with(&b))
}

/// The package that the files of the folder `dir` are of, as far as a folder
/// called like the language says where packages start.
fn package_of(dir: &Path) -> Option<PathBuf> {
    let parts: Vec<_> = dir.components().collect();
    let at = parts.iter().rposition(|part| {
        part.as_os_str()
            .to_str()
            .is_some_and(|part| matches!(part, "java" | "kotlin" | "scala"))
    })?;
    Some(parts[at + 1..].iter().collect())
}

/// Whether members of a type name each other without a receiver.
fn sees_own_members(language: &str) -> bool {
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
            | "objc"
            | "objective_c"
    )
}

/// The value a chain has before its next step calls it, when calling it gives
/// `value`.
fn called_value(value: Value) -> Value {
    match value {
        Value::Of(ty) => Value::Itself(ty),
        value => value,
    }
}

/// What `value` holds once waited for or found present; itself, when it is no
/// promise and no optional.
fn unwrapped(value: Value) -> Value {
    match value {
        Value::Of(ty) if ty.home.is_none() && is_wrapper(&ty.name) => {
            ty.args.into_iter().next().unwrap_or(Value::Unknown)
        }
        value => value,
    }
}

/// Whether the library type `name` holds one value that is waited for, locked
/// or may be missing.
fn is_wrapper(name: &str) -> bool {
    matches!(
        name,
        "Option"
            | "Optional"
            | "Result"
            | "Promise"
            | "PromiseLike"
            | "Future"
            | "FutureOr"
            | "CompletableFuture"
            | "Task"
            | "ValueTask"
            | "Awaitable"
            | "Coroutine"
            | "Deferred"
            | "Try"
            | "Maybe"
            | "Mono"
            | "Single"
            | "LazyLock"
            | "OnceLock"
            | "Mutex"
            | "RwLock"
    )
}

/// Whether a type outside the project holds something of it, or something not
/// known.
fn holds_project_types(ty: &Type) -> bool {
    ty.args.iter().any(|arg| match arg {
        Value::Unknown => true,
        Value::Of(ty) | Value::Itself(ty) | Value::Above(ty) => {
            ty.home.is_some() || holds_project_types(ty)
        }
        Value::Outside | Value::Module(..) => false,
    })
}

/// Whether a type outside the project finds its last argument by its first.
fn is_map(ty: &Type) -> bool {
    ty.home.is_none()
        && ty.args.len() >= 2
        && (ty.name == MAP
            || ty.name.ends_with("Map")
            || ty.name.ends_with("Dictionary")
            || matches!(
                ty.name.as_str(),
                "dict"
                    | "Dict"
                    | "defaultdict"
                    | "OrderedDict"
                    | "Record"
                    | "Hash"
                    | "Mapping"
                    | "MutableMapping"
                    | "unordered_map"
                    | "Hashtable"
                    | "KeyValuePair"
            ))
}

/// Methods any value may have that give the value itself.
fn gives_itself(name: &str) -> bool {
    matches!(
        name,
        "unwrap"
            | "expect"
            | "clone"
            | "cloned"
            | "copied"
            | "to_owned"
            | "as_ref"
            | "as_mut"
            | "as_deref"
            | "borrow"
            | "borrow_mut"
            | "into"
            | "unwrap_or_default"
            | "also"
            | "apply"
            | "tap"
            | "dup"
            | "freeze"
            | "itself"
            | "retain"
            | "autorelease"
            | "init"
            | "asStateFlow"
            | "requireNonNull"
            | "ConfigureAwait"
            | "with"
    )
}

/// Methods of a container that give one of its kind with the same elements,
/// in lowercase without underscores.
const GIVE_THE_SAME: &[&str] = &[
    "iter",
    "itermut",
    "intoiter",
    "filter",
    "where",
    "skip",
    "take",
    "skipwhile",
    "takewhile",
    "rev",
    "reverse",
    "reversed",
    "sort",
    "sorted",
    "sortby",
    "sortedby",
    "sortedwith",
    "sortwith",
    "orderby",
    "orderbydescending",
    "thenby",
    "distinct",
    "unique",
    "uniq",
    "dedup",
    "tolist",
    "toarray",
    "tovec",
    "toset",
    "tomutablelist",
    "toa",
    "stream",
    "parallelstream",
    "slice",
    "concat",
    "append",
    "plus",
    "drop",
    "dropwhile",
    "dropfirst",
    "droplast",
    "prefix",
    "suffix",
    "peekable",
    "chain",
    "lock",
    "read",
    "write",
    "collect",
    "asenumerable",
    "asreadonly",
    "asqueryable",
    "reject",
    "limit",
    "assequence",
    "toseq",
    "copy",
    "shuffled",
    "iterator",
    "compact",
    "flatten",
    "ok",
    "okor",
    "okorelse",
    "maperr",
    "orelse",
    "or",
    "catch",
    "finally",
    "includes",
    "include",
    "asnotracking",
    "tail",
    "listiterator",
];

/// Methods of a container that give one of its elements, in lowercase without
/// underscores.
const GIVE_ONE: &[&str] = &[
    "first",
    "last",
    "get",
    "getmut",
    "pop",
    "popfront",
    "popback",
    "next",
    "nextback",
    "at",
    "find",
    "findlast",
    "shift",
    "min",
    "max",
    "minby",
    "maxby",
    "single",
    "firstordefault",
    "lastordefault",
    "singleordefault",
    "elementat",
    "elementatordefault",
    "firstornull",
    "lastornull",
    "singleornull",
    "getornull",
    "getorelse",
    "getordefault",
    "getordie",
    "unwrap",
    "expect",
    "unwrapor",
    "unwraporelse",
    "unwrapordefault",
    "orelsethrow",
    "orelseget",
    "value",
    "result",
    "peek",
    "nth",
    "head",
    "detect",
    "sample",
    "remove",
    "removefirst",
    "removelast",
    "removeat",
    "front",
    "back",
    "top",
    "poll",
    "element",
    "findfirst",
    "findany",
    "firstwhere",
    "lastwhere",
    "singlewhere",
    "join",
    "await",
    "headoption",
    "lastoption",
    "getvalue",
    "setdefault",
    "computeifabsent",
    "putifabsent",
    "getoradd",
    "getorput",
    "dequeue",
    "firstorfail",
    "fetch",
    "dig",
    "findorfail",
    "getfirst",
    "getlast",
    "waitforresult",
    "getresult",
];
