//! The names a file's code binds — parameters, variables, loop variables, what
//! a pattern takes apart, fields — each with where it holds and what it is
//! given: a type its declaration writes, the value it is declared with, what a
//! method passes to the function it is a parameter of.
//!
//! They tell what a call's receiver is ([`Bindings::chain`]), and what the
//! file's own names give wherever they are used ([`Bindings::facts`]).

use super::*;
use crate::parser::entity_extraction::js_object_name;
use crate::parser::symbol_table::UNNAMED;
use crate::parser::typing::{Chain, FactKind, Step, TypeFact};
use std::cell::{Cell, OnceCell};
use std::collections::{HashMap, HashSet};

/// What a scope's names are, besides bound in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ScopeKind {
    /// The file's own, which others may use: its variables and constants.
    File,
    /// A type's: its fields.
    Type,
    /// A function's.
    Function,
    /// A block's, a loop's, a branch's.
    Block,
}

/// A part of the file whose names hold in it alone.
#[derive(Debug, Clone, Copy)]
struct Scope {
    start: usize,
    end: usize,
    kind: ScopeKind,
}

/// Where a name's value comes from.
#[derive(Debug, Clone)]
enum Source<'t> {
    /// The type its declaration writes.
    Typed(String),
    /// The value it is declared with.
    Value(Node<'t>),
    /// What the call `.0` passes to a function given to it, by position.
    Passed(Node<'t>, usize),
    /// Nothing the file tells.
    Unknown,
}

/// What a name is given: the steps from a source to it.
#[derive(Debug, Clone)]
struct Given<'t> {
    source: Source<'t>,
    steps: Vec<Step>,
}

impl<'t> Given<'t> {
    fn unknown() -> Self {
        Source::Unknown.into()
    }

    fn then(&self, step: Step) -> Self {
        let mut given = self.clone();
        given.steps.push(step);
        given
    }
}

impl<'t> From<Source<'t>> for Given<'t> {
    fn from(source: Source<'t>) -> Self {
        Self {
            source,
            steps: Vec::new(),
        }
    }
}

/// A name bound in a scope.
struct Binding<'t> {
    scope: usize,
    /// Where it starts to hold: a declaration's value is read before.
    from: usize,
    /// Whether it holds before that too: a field, a file's variable.
    anywhere: bool,
    given: Given<'t>,
    /// Its value, once asked for.
    chain: OnceCell<Option<Chain>>,
    /// Whether its value is being read: a name given itself has none.
    reading: Cell<bool>,
}

/// What a name stands for at a place in the file.
pub(super) enum Bound {
    /// A name the file binds there, of a value it tells, or does not.
    Here(Option<Chain>),
    /// One it does not bind.
    Free,
}

/// The names a file's code binds ([module](self)).
pub(super) struct Bindings<'t> {
    pub(super) content: &'t str,
    pub(super) language: &'t str,
    scopes: Vec<Scope>,
    /// What the types and the namespaces among the scopes are called.
    called: HashMap<usize, &'t str>,
    /// The scopes of C++ templates, which hold what one declares and nothing
    /// else.
    templates: HashSet<usize>,
    /// How the scopes nest, once asked for.
    nest: OnceCell<Nest>,
    names: Vec<(&'t str, Binding<'t>)>,
    by_name: HashMap<&'t str, Vec<usize>>,
    /// The members assigned through `self` or `this`: `self.cart = Cart()`.
    assigned: Vec<(&'t str, Given<'t>, Node<'t>)>,
    /// What each function returns, where it says so.
    returned: Vec<Node<'t>>,
    /// The parameters of generic types and functions, with the scope of each
    /// and the bound it has, if any.
    type_parameters: Vec<(&'t str, usize, Option<&'t str>)>,
    /// Facts the syntax states by itself: a Go struct's embedded types, a type's
    /// parameters.
    stated: Vec<(TypeFact, usize)>,
    /// What the file calls its own names for others: `export { load as get }`.
    exported: Vec<TypeFact>,
    /// The names tested to be of a type, each with the scope where they are:
    /// `cart` in the branch of `if isinstance(cart, Cart):`.
    narrowed: Vec<(&'t str, usize)>,
    /// The types of functions' parameters, each with its place: what a function
    /// given for one is passed.
    taken: Vec<(String, usize)>,
    /// JavaScript's objects that the file puts functions in, each with what it
    /// is besides: `app` of `const app = new App(); app.start = () => {}`.
    objects: Vec<(&'t str, Option<Given<'t>>)>,
    /// Where each line starts.
    lines: Vec<usize>,
}

/// Languages whose blocks hold no names of their own: a name bound in one is
/// the whole function's.
fn is_function_scoped(language: &str) -> bool {
    matches!(language, "python" | "ruby" | "php" | "bash")
}

/// Languages where assigning to a name declares it.
fn assigning_declares(language: &str) -> bool {
    matches!(language, "python" | "ruby" | "php" | "bash")
}

/// Languages whose members name each other's fields without a receiver.
pub(super) fn sees_own_fields(language: &str) -> bool {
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
            | "solidity"
            | "objc"
            | "objective_c"
            | "fsharp"
    )
}

/// The scope a node of `kind` opens, if any.
fn scope_kind(
    kind: &str,
    language: &str,
    config: &crate::parser::language_config::LanguageNodeConfig,
) -> Option<ScopeKind> {
    if [
        &config.class_nodes,
        &config.struct_nodes,
        &config.interface_nodes,
        &config.trait_nodes,
        &config.enum_nodes,
    ]
    .iter()
    .any(|kinds| matches_node_type(kind, kinds))
        || matches!(
            kind,
            "impl_item"
                | "class_implementation"
                | "object_definition"
                | "object_declaration"
                | "companion_object"
                | "extension_declaration"
                | "type_definition"
                | "record_declaration"
                | "object_type"
                | "struct_type"
                | "interface_type"
        )
    {
        // C's `typedef` is no type of its own.
        return (kind != "type_definition" || language == "fsharp").then_some(ScopeKind::Type);
    }
    if matches!(
        kind,
        "namespace_definition"
            | "namespace_declaration"
            | "file_scoped_namespace_declaration"
            | "namespace_block"
            | "mod_item"
            | "internal_module"
            | "named_module"
            | "module_defn"
    ) || (kind == "module" && language != "python")
    {
        return Some(ScopeKind::File);
    }
    if matches_node_type(kind, &config.function_nodes)
        || matches!(
            kind,
            "closure_expression"
                | "arrow_function"
                | "function_expression"
                | "generator_function"
                | "generator_function_declaration"
                | "lambda_expression"
                | "lambda_literal"
                | "lambda"
                | "anonymous_function"
                | "anonymous_function_creation_expression"
                | "anonymous_method_expression"
                | "func_literal"
                | "fun_expression"
                | "block_literal"
                | "block_expression_literal"
                | "do_block"
                | "method_declaration"
                | "function_declaration"
                | "constructor_declaration"
                | "local_function_statement"
                | "accessor_declaration"
                | "function_or_value_defn"
        )
        || (language == "ruby" && kind == "block")
    {
        return Some(ScopeKind::Function);
    }
    if is_comprehension(kind) {
        return Some(ScopeKind::Block);
    }
    if is_function_scoped(language) {
        return None;
    }
    // `if let`, a loop, a match's arm, a catch: what each binds holds in it.
    let opens = kind.ends_with("block")
        || kind.ends_with("body")
        || (kind.starts_with("for") && !kind.starts_with("formal"))
        || kind.starts_with("while")
        || kind.starts_with("if_")
        || kind.starts_with("switch")
        || kind.starts_with("catch")
        || kind.ends_with("_arm")
        || matches!(
            kind,
            "compound_statement"
                | "statements"
                | "statement_list"
                | "enhanced_for_statement"
                | "case_clause"
                | "type_case"
                | "expression_case"
                | "try_with_resources_statement"
                | "using_statement"
                | "when_entry"
                | "rule"
        );
    opens.then_some(ScopeKind::Block)
}

/// The kinds of a list or generator built from a loop, whose names hold
/// before the loop is written: `[o.total() for o in orders]`.
fn is_comprehension(kind: &str) -> bool {
    matches!(
        kind,
        "list_comprehension"
            | "set_comprehension"
            | "dictionary_comprehension"
            | "generator_expression"
    )
}

/// The kinds of a type's or function's list of type parameters.
const TYPE_PARAMETERS: &[&str] = &[
    "type_parameters",
    "type_parameter_list",
    "template_parameter_list",
    "type_arguments_declaration",
];

/// Languages where a name tested to be of a type is of it in the branch.
const NARROWS: &[&str] = &[
    "python",
    "javascript",
    "typescript",
    "tsx",
    "php",
    "kotlin",
    "dart",
    "ruby",
];

/// Languages whose doc comments write the types their code need not.
const DOCUMENTS_TYPES: &[&str] = &["javascript", "php"];

/// How deep a tree is read; more nested code binds nothing here.
const MAX_DEPTH: usize = 512;

impl<'t> Bindings<'t> {
    /// Read the names `tree`'s code binds.
    pub(super) fn read(tree: &'t Tree, content: &'t str, language: &'t str) -> Self {
        let root = tree.root_node();
        let mut read = Self {
            content,
            language,
            scopes: vec![Scope {
                start: root.start_byte(),
                end: root.end_byte(),
                kind: ScopeKind::File,
            }],
            called: HashMap::new(),
            templates: std::collections::HashSet::new(),
            nest: OnceCell::new(),
            names: Vec::new(),
            by_name: HashMap::new(),
            assigned: Vec::new(),
            returned: Vec::new(),
            type_parameters: Vec::new(),
            stated: Vec::new(),
            exported: Vec::new(),
            narrowed: Vec::new(),
            taken: Vec::new(),
            objects: Vec::new(),
            lines: std::iter::once(0)
                .chain(content.match_indices('\n').map(|(at, _)| at + 1))
                .collect(),
        };
        // Markup, queries and the shell have no values with members.
        if matches!(
            language,
            "html" | "sql" | "graphql" | "bash" | "vue" | "svelte"
        ) {
            return read;
        }
        let config = get_language_config(language);
        // What JavaScript's functions are put in.
        let has_objects = matches!(language, "javascript" | "typescript" | "tsx");
        let mut objects: HashSet<String> = HashSet::new();
        // The scope each kind opens, asked once per kind.
        let mut opens: HashMap<u16, Option<ScopeKind>> = HashMap::new();
        let mut cursor = root.walk();
        // The nodes around the cursor's, each with the scope it is or is in.
        let mut around: Vec<(Node<'t>, usize)> = vec![(root, 0)];
        let mut descend = cursor.goto_first_child();
        while descend {
            let node = cursor.node();
            let mut enter = false;
            if node.is_named() {
                let &(parent, mut scope) = around.last().unwrap_or(&(root, 0));
                let mut opened = *opens
                    .entry(node.kind_id())
                    .or_insert_with(|| scope_kind(node.kind(), language, config));
                // `type Props = { cart: Cart }` has members; an object's type
                // written in a signature has no name to have them by.
                if opened == Some(ScopeKind::Type)
                    && node.kind() == "object_type"
                    && !is_alias_of(&around)
                {
                    opened = Some(ScopeKind::Block);
                }
                // Dart's `declaration` is a field's as well as a constructor's.
                if opened == Some(ScopeKind::Function)
                    && node.kind() == "declaration"
                    && !(0..node.named_child_count())
                        .filter_map(|at| node.named_child(u32::try_from(at).ok()?))
                        .any(|child| child.kind().ends_with("signature"))
                {
                    opened = None;
                }
                // A function's or a loop's body is its own scope already.
                let within = read.scopes[scope];
                let is_body = opened == Some(ScopeKind::Block)
                    && parent.start_byte() == within.start
                    && parent.end_byte() == within.end
                    && scope != 0;
                if let Some(kind) = opened.filter(|_| !is_body) {
                    scope = read.part(node.start_byte(), end_of(node, language), kind);
                    if matches!(kind, ScopeKind::File | ScopeKind::Type)
                        && let Some(name) = read.name_of(node)
                    {
                        read.called.insert(scope, name);
                    }
                }
                read.declare(node, scope, &around);
                if has_objects {
                    objects.extend(js_object_name(node, content));
                }
                if around.len() < MAX_DEPTH && cursor.goto_first_child() {
                    around.push((node, scope));
                    enter = true;
                }
            }
            if enter {
                continue;
            }
            while !cursor.goto_next_sibling() {
                if !cursor.goto_parent() {
                    descend = false;
                    break;
                }
                around.pop();
                if around.is_empty() {
                    descend = false;
                    break;
                }
            }
        }
        for (at, (name, _)) in read.names.iter().enumerate() {
            read.by_name.entry(name).or_default().push(at);
        }
        read.name_objects(&objects);
        read
    }

    /// Have the file's variables among `objects` be of types of their own names,
    /// which have the functions put in them.
    fn name_objects(&mut self, objects: &HashSet<String>) {
        for (name, binding) in &mut self.names {
            if self.scopes[binding.scope].kind != ScopeKind::File || !objects.contains(*name) {
                continue;
            }
            let was = std::mem::replace(
                &mut binding.given,
                Source::Typed((*name).to_string()).into(),
            );
            let is_literal = matches!(&was.source, Source::Value(value) if value.kind() == "object")
                && was.steps.is_empty();
            self.objects.push((name, (!is_literal).then_some(was)));
        }
    }

    /// Open a scope from the byte `start` to `end`.
    fn part(&mut self, start: usize, end: usize, kind: ScopeKind) -> usize {
        self.scopes.push(Scope { start, end, kind });
        self.scopes.len() - 1
    }

    /// What the type or namespace `node` is called: of `impl Report for Cart`,
    /// `Cart`.
    fn name_of(&self, node: Node<'t>) -> Option<&'t str> {
        let name = node
            .child_by_field_name("name")
            .or_else(|| node.child_by_field_name("type"))
            .or_else(|| {
                let mut cursor = node.walk();
                node.named_children(&mut cursor)
                    .find(|child| NAME_KINDS.contains(&child.kind()) || child.kind() == "constant")
            })?;
        let name = self.text(name);
        let name = name.split(['<', '(', '[']).next().unwrap_or(name).trim();
        (!name.is_empty()).then_some(name)
    }

    /// What `entity`, a type, is declared in.
    pub(super) fn within(&self, entity: &Entity) -> Within {
        let location = entity.location();
        let byte = |line: u32, column: u32| {
            let line = usize::try_from(line).unwrap_or(1).saturating_sub(1);
            let start = self.lines.get(line).copied().unwrap_or_default();
            start + usize::try_from(column).unwrap_or_default()
        };
        let start = byte(location.start_line, location.start_column);
        let end = byte(location.end_line, location.end_column);
        // F#'s types are in no other: the scope around one is its own, which
        // starts with the word `type` before it.
        let is_own = |scope: &usize| {
            self.language == "fsharp" && self.scopes[*scope].kind == ScopeKind::Type
        };
        self.nest()
            .holding(start, end, true)
            .find(|scope| !self.templates.contains(scope) && !is_own(scope))
            .map_or_else(|| Within::File(String::new()), |scope| self.scope(scope))
    }

    /// The scopes around the byte `at`, the innermost first, the file's last.
    pub(super) fn around(&self, at: usize) -> impl Iterator<Item = Within> {
        let file = Within::File(String::new());
        self.nest()
            .holding(at, at, false)
            .filter(|scope| !self.templates.contains(scope))
            .map(|scope| self.scope(scope))
            .filter(|scope| *scope != Within::File(String::new()))
            .chain(std::iter::once(file))
    }

    fn nest(&self) -> &Nest {
        self.nest
            .get_or_init(|| Nest::new(self.scopes.iter().map(|scope| (scope.start, scope.end))))
    }

    /// The scope of the number `scope` as what a type is declared in.
    fn scope(&self, scope: usize) -> Within {
        let name = |scope: usize| self.called.get(&scope).copied();
        match self.scopes[scope].kind {
            ScopeKind::Type => {
                let name = name(scope).map(|name| last_segment(name).to_string());
                Within::Type(scope, name)
            }
            ScopeKind::Function | ScopeKind::Block => Within::Local(scope),
            ScopeKind::File => {
                let of = self.scopes[scope];
                let mut path: Vec<&str> = self
                    .nest()
                    .holding(of.start, of.end, false)
                    .filter(|around| self.scopes[*around].kind == ScopeKind::File)
                    .filter_map(name)
                    .collect();
                path.reverse();
                Within::File(path.join("::"))
            }
        }
    }

    /// The line, from 1, that the byte `at` is on.
    pub(super) fn line_at(&self, at: usize) -> u32 {
        let line = self.lines.partition_point(|start| *start <= at);
        u32::try_from(line).unwrap_or(u32::MAX)
    }

    pub(super) fn text(&self, node: Node) -> &'t str {
        self.content
            .get(node.start_byte()..node.end_byte())
            .unwrap_or_default()
    }

    /// Bind `name` in `scope` to `given`, from the byte `from` on.
    fn bind(&mut self, name: Node<'t>, scope: usize, from: usize, given: Given<'t>) {
        let text = self.text(name).trim().trim_start_matches('$');
        if text.is_empty() || text == "_" {
            return;
        }
        // `cart = None`, then `cart = Cart()`: the first says nothing of it.
        let is_nothing = matches!(&given.source, Source::Value(value) if self.is_nothing(*value));
        let given = if is_nothing { Given::unknown() } else { given };
        if is_nothing
            && self
                .names
                .iter()
                .rev()
                .any(|(bound, binding)| *bound == text && binding.scope == scope)
        {
            return;
        }
        // What is tested to be of a type is of another once it is given one.
        let of = self.scopes[scope];
        for at in 0..self.narrowed.len() {
            let (name, part) = self.narrowed[at];
            let within = self.scopes[part];
            if name == text
                && (within.start..within.end).contains(&from)
                && of.start <= within.start
                && within.end <= of.end
            {
                self.push(text, part, from, given.clone());
            }
        }
        self.push(text, scope, from, given);
    }

    /// Bind the name `name` in `scope` to `given`, from the byte `from` on.
    fn push(&mut self, name: &'t str, scope: usize, from: usize, given: Given<'t>) {
        self.names.push((
            name,
            Binding {
                scope,
                from,
                anywhere: matches!(self.scopes[scope].kind, ScopeKind::File | ScopeKind::Type),
                given,
                chain: OnceCell::new(),
                reading: Cell::new(false),
            },
        ));
    }

    /// Whether `node` is nothing (`null`, `None`) or declares what is given
    /// later.
    fn is_nothing(&self, node: Node) -> bool {
        matches!(
            self.text(node).trim(),
            "null" | "None" | "nil" | "undefined" | "nullptr" | "NULL" | "Nothing" | "null!"
        )
    }

    /// The type `node` declares, as written, where its grammar has it.
    fn declared_type(&self, node: Node<'t>) -> Option<Given<'t>> {
        let typed = |text: &str| {
            let text = text.trim_start_matches(':').trim();
            Chain::typed(text).map(|chain| match chain.0.into_iter().next() {
                Some(Step::Typed(text)) => Source::Typed(text).into(),
                _ => Given::unknown(),
            })
        };
        if self.language == "vb_net" {
            let mut cursor = node.walk();
            let clause = node
                .named_children(&mut cursor)
                .find(|child| child.kind() == "as_clause")?;
            return typed(&vb_type(self.content.get(clause.start_byte()..)?));
        }
        let ty = node.child_by_field_name("type").or_else(|| {
            let mut cursor = node.walk();
            node.named_children(&mut cursor).find(|child| {
                matches!(child.kind(), "type_annotation" | "type")
                    || (child.kind().ends_with("_type") && child.kind() != "implicit_type")
                    // Java's `Order... orders`.
                    || (node.kind() == "spread_parameter" && child.kind().ends_with("type_identifier"))
            })
        })?;
        if matches!(
            ty.kind(),
            "implicit_type" | "placeholder_type_specifier" | "inferred_type" | "type_alias"
        ) || matches!(
            self.text(ty).trim(),
            "var" | "auto" | "let" | "const" | "final"
        ) {
            return None;
        }
        // A struct's own definition is no name of a type: `struct { … } cart;`.
        if matches!(
            ty.kind(),
            "struct_specifier" | "union_specifier" | "enum_specifier"
        ) && let Some(name) = ty.child_by_field_name("name")
        {
            return typed(self.text(name));
        }
        typed(self.text(ty))
    }

    /// What `node` declares its names with: the type it writes, else its
    /// value.
    fn given(&self, node: Node<'t>, value: Option<Node<'t>>) -> Given<'t> {
        self.declared_type(node)
            .or_else(|| value.map(|value| Source::Value(value).into()))
            .unwrap_or_else(Given::unknown)
    }

    /// Bind what `node` declares, in `scope`; `around` are the nodes it is in,
    /// the nearest last.
    #[allow(clippy::too_many_lines)]
    fn declare(&mut self, node: Node<'t>, scope: usize, around: &[(Node<'t>, usize)]) {
        let field = |name: &str| node.child_by_field_name(name);
        let parent = around.last().map(|(node, _)| *node);
        let kind = node.kind();
        match kind {
            // `let cart: Cart = load();`, a constant, a field with its name.
            "let_declaration"
            | "const_item"
            | "static_item"
            | "let_condition"
            | "val_definition"
            | "var_definition"
            | "val_declaration"
            | "initialized_variable_definition"
            | "state_variable_declaration"
            | "struct_member"
            | "public_field_definition"
            | "field_definition"
            | "property_signature"
            | "named_expression"
            | "resource"
            | "enum_variant"
            | "class_parameter"
            | "dim_statement"
            | "variable_declarator"
            | "initialized_identifier"
            | "static_final_declaration"
            | "const_element"
            | "constant_declarator"
                if parent.is_none_or(|parent| parent.kind() != "spread_parameter") =>
            {
                let Some(name) = ["pattern", "name", "property"].into_iter().find_map(field) else {
                    // Kotlin's constructor parameters: `val cart: Cart`.
                    if kind == "class_parameter" {
                        self.declare_parameter(node, scope, around);
                    }
                    return;
                };
                let value = field("value").or_else(|| field("initializer")).or_else(|| {
                    // C#'s declarators have their value in no field.
                    (self.language == "c_sharp")
                        .then(|| last_named_child(node))
                        .flatten()
                        .filter(|value| *value != name && value.kind() != "bracketed_argument_list")
                });
                // A module, which an import binds: `const db = require("./db")`.
                if value.is_some_and(|value| self.text(value).starts_with("require(")) {
                    return;
                }
                // Java, C# and Dart write the type before the declarators.
                let typed = self.declared_type(node).or_else(|| {
                    matches!(
                        kind,
                        "variable_declarator"
                            | "initialized_identifier"
                            | "static_final_declaration"
                    )
                    .then(|| {
                        around
                            .iter()
                            .rev()
                            .take(2)
                            .take_while(|(node, _)| {
                                node.kind().contains("declaration")
                                    || node.kind() == "initialized_identifier_list"
                            })
                            .find_map(|(node, _)| self.declared_type(*node))
                    })
                    .flatten()
                });
                let typed = typed.or_else(|| self.documented(node, name));
                let is_typed = typed.is_some();
                let given = typed
                    .or_else(|| value.map(|value| Source::Value(value).into()))
                    .unwrap_or_else(Given::unknown);
                let from = if is_typed {
                    name.end_byte()
                } else {
                    node.end_byte()
                };
                self.declare_placed(node, &given, around);
                self.bind_pattern(name, scope, from, &given);
            }
            // Go's, of several names at once.
            "var_spec" | "const_spec" | "short_var_declaration" | "range_clause" => {
                self.declare_go(node, scope);
            }
            // Kotlin's and Swift's `val cart: Cart = load()`, C#'s and PHP's
            // properties, Objective-C's.
            "property_declaration" => self.declare_property(node, scope),
            "declaration"
            | "field_declaration"
            | "parameter_declaration"
            | "optional_parameter_declaration"
            | "for_range_loop"
                if matches!(self.language, "c" | "cpp" | "cuda" | "objc" | "objective_c") =>
            {
                if !is_of_a_declared_function(node) {
                    self.declare_c(node, scope);
                }
            }
            "field_declaration" | "parameter_declaration" | "variadic_parameter_declaration" => {
                let mut cursor = node.walk();
                let names: Vec<Node> = node.children_by_field_name("name", &mut cursor).collect();
                let Some(mut given) = self.declared_type(node) else {
                    return;
                };
                if kind == "variadic_parameter_declaration" {
                    given = given.then(Step::Listed);
                }
                // A type a Go struct embeds lends it its members, and is a
                // field of its own name.
                if names.is_empty()
                    && self.language == "go"
                    && kind == "field_declaration"
                    && let Some(ty) = field("type")
                {
                    if let Source::Typed(text) = &given.source {
                        self.state(FactKind::Supertype, text.clone(), node.start_byte());
                    }
                    let name = match ty.kind() {
                        "qualified_type" | "generic_type" => ty
                            .child_by_field_name("name")
                            .or_else(|| ty.child_by_field_name("type")),
                        _ => Some(ty),
                    };
                    if let Some(name) = name {
                        self.bind(name, scope, node.end_byte(), given);
                    }
                    return;
                }
                // Those of an enum's variant are known by it: `Failed#why`.
                let variant = around
                    .iter()
                    .rev()
                    .take(2)
                    .find(|(node, _)| node.kind() == "enum_variant")
                    .and_then(|(node, _)| node.child_by_field_name("name"));
                if let (Some(variant), Source::Typed(text)) = (variant, &given.source) {
                    for name in names {
                        if let Some(gives) = Chain::typed(text) {
                            self.stated.push((
                                TypeFact {
                                    name: format!("{}#{}", self.text(variant), self.text(name)),
                                    owner: None,
                                    kind: FactKind::Value,
                                    gives: gives.encode(),
                                },
                                variant.start_byte(),
                            ));
                        }
                    }
                    return;
                }
                for name in names {
                    self.bind(name, scope, name.end_byte(), given.clone());
                }
            }
            // Rust's `struct Meters(f64)`, `Paid(Receipt)`, `Failed { why: Error }`.
            "ordered_field_declaration_list" => {
                if let Some(parent) = parent {
                    self.declare_ordered(node, parent);
                }
            }
            "export_statement" if field("source").is_none() => self.declare_exported(node),
            // A trait's `type Error: SinkError;`.
            "associated_type" => {
                let bound = field("bounds").and_then(|bounds| telling_bound(self.text(bounds)));
                if let (Some(name), Some(gives)) = (field("name"), bound.and_then(Chain::typed)) {
                    self.stated.push((
                        TypeFact {
                            name: self.text(name).to_string(),
                            owner: None,
                            kind: FactKind::Alias,
                            gives: gives.encode(),
                        },
                        node.start_byte(),
                    ));
                }
            }
            // `where T: Shape`, `where T : Shape`.
            "where_predicate" => {
                if let (Some(name), Some(bounds)) = (field("left"), field("bounds")) {
                    let (name, bounds) = (self.text(name), self.text(bounds));
                    self.bound(name, scope, bounds);
                }
            }
            "type_parameter_constraints_clause" | "type_constraint" | "inheritance_constraint" => {
                let mut cursor = node.walk();
                let parts: Vec<Node> = node
                    .named_children(&mut cursor)
                    .filter(|part| !self.text(*part).ends_with("()"))
                    .filter(|part| !matches!(self.text(*part), "class" | "struct" | "notnull"))
                    .collect();
                if let [name, bound, ..] = parts[..] {
                    let (name, bound) = (self.text(name), self.text(bound));
                    self.bound(name, scope, bound);
                }
            }
            "type_elem" if parent.is_some_and(|parent| parent.kind() == "interface_type") => {
                self.state(
                    FactKind::Supertype,
                    self.text(node).to_string(),
                    node.start_byte(),
                );
            }
            "assignment" | "assignment_expression" => self.declare_assigned(node, scope),
            "function_or_value_defn" => {
                let mut cursor = node.walk();
                let left = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "value_declaration_left");
                if let (Some(left), Some(outer)) = (left, around.last()) {
                    let given = self.given(node, field("body"));
                    self.bind_pattern(left, outer.1, left.end_byte(), &given);
                    if let Some((_, binding)) = self.names.last_mut() {
                        binding.anywhere = true;
                    }
                }
            }
            "variable_declaration_statement" => {
                let Some(declared) = node.named_child(0) else {
                    return;
                };
                let given = self.given(declared, field("value"));
                if let Some(name) = declared.child_by_field_name("name") {
                    self.bind(name, scope, node.end_byte(), given);
                }
            }
            "variable_declaration"
                if parent.is_some_and(|p| p.kind() == "variable_declaration_tuple") =>
            {
                let given = self.given(node, None);
                if let Some(name) = field("name") {
                    self.bind(name, scope, node.end_byte(), given);
                }
            }
            // `with open(path) as file`, `except OSError as error`.
            "as_pattern" => {
                // Python's `case Cart() as cart` names it in no field.
                let is_case = parent.is_some_and(|parent| parent.kind() == "case_pattern");
                let alias = field("alias")
                    .or_else(|| last_named_child(node).filter(|_| is_case))
                    .filter(|alias| Some(*alias) != node.named_child(0));
                let (Some(value), Some(alias)) = (node.named_child(0), alias) else {
                    return;
                };
                let class = value
                    .named_child(0)
                    .filter(|class| is_case && class.kind() == "class_pattern")
                    .and_then(|class| class.named_child(0));
                let given = if let Some(class) = class {
                    Source::Typed(self.text(class).to_string())
                } else if is_case {
                    Source::Unknown
                } else if around
                    .iter()
                    .rev()
                    .take(2)
                    .any(|(node, _)| node.kind().starts_with("except"))
                {
                    Source::Typed(self.text(value).to_string())
                } else {
                    Source::Value(value)
                };
                self.bind_pattern(alias, scope, node.end_byte(), &given.into());
            }
            // Patterns that write the type of what they bind.
            "declaration_pattern" | "declaration_expression" | "catch_declaration" => {
                let given = self
                    .declared_type(node)
                    .or_else(|| self.tried(node))
                    .unwrap_or_else(Given::unknown);
                if let Some(name) = field("name") {
                    self.bind(name, scope, name.end_byte(), given);
                }
            }
            "typed_pattern"
                if parent.is_none_or(|parent| {
                    !matches!(parent.kind(), "argument_patterns" | "repeat_pattern")
                        || self.language == "fsharp"
                }) =>
            {
                let given = self.given(node, None);
                if let Some(name) = field("pattern").or_else(|| node.named_child(0)) {
                    self.bind_pattern(name, scope, name.end_byte(), &given);
                }
            }
            "instanceof_expression" => {
                if let (Some(ty), Some(name)) = (field("right"), field("name")) {
                    let given = Source::Typed(self.text(ty).to_string());
                    self.bind(name, scope, name.end_byte(), given.into());
                }
            }
            "catch_formal_parameter" => {
                let mut cursor = node.walk();
                let ty = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "catch_type");
                let given = ty.map_or_else(Given::unknown, |ty| {
                    Source::Typed(self.text(ty).to_string()).into()
                });
                if let Some(name) = field("name") {
                    self.bind(name, scope, name.end_byte(), given);
                }
            }
            "catch_clause" => {
                let name = field("name").or_else(|| field("parameter"));
                if let Some(name) = name {
                    let given = self.given(node, None);
                    self.bind_pattern(name, scope, name.end_byte(), &given);
                }
            }
            "rescue" => {
                if let Some(name) = field("variable").and_then(|variable| variable.named_child(0)) {
                    let only = field("exceptions").filter(|e| e.named_child_count() == 1);
                    let given = only.map_or_else(Given::unknown, |ty| {
                        Source::Typed(self.text(ty).to_string()).into()
                    });
                    self.bind(name, scope, name.end_byte(), given);
                }
            }
            // What a match takes apart, in each of its arms.
            "match_arm" | "case_clause" | "rule"
                if matches!(self.language, "rust" | "scala" | "fsharp") =>
            {
                let matched = around
                    .iter()
                    .rev()
                    .find(|(node, _)| node.kind() == "match_expression")
                    .and_then(|(node, _)| {
                        node.child_by_field_name("value")
                            .or_else(|| node.named_child(0))
                    });
                if let (Some(pattern), Some(value)) = (field("pattern"), matched) {
                    self.bind_pattern(
                        pattern,
                        scope,
                        pattern.end_byte(),
                        &Source::Value(value).into(),
                    );
                }
            }
            // Python's `case Cart():`, of the name it matches.
            "case_clause" if self.language == "python" => {
                let class = node
                    .named_child(0)
                    .and_then(|pattern| pattern.named_child(0))
                    .filter(|class| class.kind() == "class_pattern")
                    .and_then(|class| class.named_child(0));
                let subject = around
                    .iter()
                    .rev()
                    .find(|(node, _)| node.kind() == "match_statement")
                    .and_then(|(node, _)| node.child_by_field_name("subject"));
                if let (Some(class), Some(subject)) = (class, subject) {
                    self.narrow(subject, self.text(class), class.end_byte(), node.end_byte());
                }
            }
            // Kotlin's `is Cart -> …`, of the name it matches.
            "when_entry" => {
                let subject = around
                    .iter()
                    .rev()
                    .find(|(node, _)| node.kind() == "when_expression")
                    .and_then(|(node, _)| node.named_child(0))
                    .filter(|subject| subject.kind() == "when_subject")
                    .and_then(|subject| subject.named_child(0));
                let ty = field("condition")
                    .filter(|test| test.kind() == "type_test" && self.text(*test).starts_with("is"))
                    .and_then(|test| test.named_child(0));
                if let (Some(subject), Some(ty)) = (subject, ty) {
                    self.narrow(subject, self.text(ty), ty.end_byte(), node.end_byte());
                }
            }
            // Ruby's `when Cart`, of the name it matches.
            "when" if self.language == "ruby" => {
                let mut cursor = node.walk();
                let patterns: Vec<Node> = node
                    .children_by_field_name("pattern", &mut cursor)
                    .collect();
                let subject = parent.and_then(|case| case.child_by_field_name("value"));
                if let (Some(subject), [only]) = (subject, patterns.as_slice()) {
                    self.narrow(subject, self.text(*only), only.end_byte(), node.end_byte());
                }
            }
            "if_statement"
            | "elif_clause"
            | "if_expression"
            | "else_if_clause"
            | "if"
            | "elsif"
            | "ternary_expression"
            | "conditional_expression"
                if NARROWS.contains(&self.language) =>
            {
                self.declare_tested(node);
            }
            // Java's `case Cart cart ->`, F#'s `:? Cart as cart ->`.
            "type_pattern" | "record_pattern_component" | "type_check_pattern" => {
                if let [ty, .., name] = named_children(node).as_slice() {
                    let given = Source::Typed(self.text(*ty).to_string());
                    self.bind_pattern(*name, scope, name.end_byte(), &given.into());
                }
            }
            // Swift's `case let cart as Cart:`.
            "pattern" if self.language == "swift" => {
                let parts = named_children(node);
                let ty = parts.iter().find(|part| part.kind().ends_with("_type"));
                let name = parts.iter().find(|part| part.kind() == "pattern");
                if let (Some(ty), Some(name)) = (ty, name) {
                    let given = Source::Typed(self.text(*ty).to_string());
                    self.bind_pattern(*name, scope, name.end_byte(), &given.into());
                }
            }
            "type_case" => {
                let alias = around
                    .iter()
                    .rev()
                    .find(|(node, _)| node.kind() == "type_switch_statement")
                    .and_then(|(node, _)| node.child_by_field_name("alias"))
                    .and_then(|alias| alias.named_child(0));
                let mut cursor = node.walk();
                let types: Vec<Node> = node.children_by_field_name("type", &mut cursor).collect();
                if let Some(alias) = alias {
                    let given = match types.as_slice() {
                        [only] => Source::Typed(self.text(*only).to_string()),
                        _ => Source::Unknown,
                    };
                    self.bind(alias, scope, node.start_byte(), given.into());
                }
            }
            // `if let cart = find() { … }`: Swift writes the parts of a
            // condition side by side.
            "if_statement" | "guard_statement" | "while_statement" if self.language == "swift" => {
                let children = children_and_fields(node);
                for (at, (name, field)) in children.iter().enumerate() {
                    if *field != Some("bound_identifier") {
                        continue;
                    }
                    let value = children[at + 1..]
                        .iter()
                        .take_while(|(child, _)| !matches!(child.kind(), "," | "{" | "else"))
                        .find(|(child, _)| child.is_named() && child.kind() != "type_annotation");
                    // `if let cart { … }` is the `cart` around it, present.
                    let given =
                        value.map_or(Source::Value(*name), |(value, _)| Source::Value(*value));
                    let from = value.map_or(name.end_byte(), |(value, _)| value.end_byte());
                    self.bind(*name, scope, from, Given::from(given));
                }
            }
            "return_statement" => self.record_returned(node, around),
            "control_transfer_statement" | "jump_expression"
                if self.text(node).starts_with("return") =>
            {
                self.record_returned(node, around);
            }
            // A function that is one expression: `() => new Cart()`.
            "arrow_function" => {
                if let Some(body) = field("body")
                    && !matches!(body.kind(), "statement_block" | "compound_statement")
                    && parent.is_none_or(|parent| !parent.kind().contains("argument"))
                {
                    self.returned.push(body);
                }
                if let Some(name) = field("parameter") {
                    let given = self.passed_to(around, node, 0);
                    self.bind(name, scope, name.end_byte(), given);
                }
            }
            "function_expression_body" => {
                if let Some(body) = last_named_child(node) {
                    self.record_returned(body, around);
                }
            }
            "function_body" if self.language == "kotlin" => {
                if let Some(body) = node.named_child(0).filter(|body| body.kind() != "block") {
                    self.returned.push(body);
                }
            }
            "function_definition" if self.language == "scala" => {
                if let Some(body) = field("body") {
                    self.returned.push(match body.kind() {
                        "block" => last_named_child(body).unwrap_or(body),
                        _ => body,
                    });
                }
            }
            "method" | "singleton_method" if self.language == "ruby" => {
                if let Some(body) = field("body") {
                    self.returned.push(match body.kind() {
                        "body_statement" => last_named_child(body).unwrap_or(body),
                        _ => body,
                    });
                }
            }
            "call" if self.language == "ruby" => self.declare_readers(node, scope),
            _ if TYPE_PARAMETERS.contains(&kind) => {
                self.declare_type_parameters(node, scope, around)
            }
            _ if is_loop(kind) || kind == "for_in_clause" || kind == "enumerator" => {
                self.declare_loop(node, scope);
            }
            _ if kind.contains("parameter") || kind == "constructor_param" => {
                self.declare_parameter(node, scope, around);
            }
            // Lambdas whose parameters are bare names: Java's, Scala's,
            // Kotlin's, Swift's.
            "variable_declaration"
            | "identifier"
            | "shorthand_property_identifier_pattern"
            | "object_pattern"
            | "assignment_pattern"
                if parent.is_some_and(|parent| {
                    matches!(
                        parent.kind(),
                        "lambda_parameters"
                            | "closure_parameters"
                            | "block_parameters"
                            | "method_parameters"
                            | "inferred_parameters"
                            | "formal_parameters"
                            | "bindings"
                            | "parameters"
                    )
                }) =>
            {
                self.declare_parameter(node, scope, around);
            }
            "implicit_parameter" => self.declare_parameter(node, scope, around),
            // F#'s untyped ones: `fun order -> …`, `let total order = …`.
            "argument_patterns" => {
                let lambda = parent.filter(|parent| parent.kind() == "fun_expression");
                for (at, name) in named_children(node).into_iter().enumerate() {
                    if name.kind() == "long_identifier" {
                        let given = lambda.map_or_else(Given::unknown, |lambda| {
                            self.passed_to(&around[..around.len() - 1], lambda, at)
                        });
                        self.bind(name, scope, name.end_byte(), given);
                    }
                }
            }
            // What a lambda that names no parameter is given: Kotlin's `it`,
            // Swift's `$0`, `$1`.
            "lambda_literal" if !names_its_parameters(node) => {
                let names: &[&'static str] = match self.language {
                    "kotlin" => &["it"],
                    "swift" => &["0", "1", "2"],
                    _ => &[],
                };
                for (at, name) in names.iter().enumerate() {
                    self.push(
                        name,
                        scope,
                        node.start_byte(),
                        self.passed_to(around, node, at),
                    );
                }
            }
            _ => {
                if let Some(name) = field("parameters").filter(|parameters| {
                    parameters.kind() == "identifier" && kind.starts_with("lambda")
                }) {
                    let given = self.passed_to(around, node, 0);
                    self.bind(name, scope, name.end_byte(), given);
                }
            }
        }
    }

    /// The parameters of a type itself are members by their place too: Scala's
    /// `case Circle(center, _)`, Kotlin's `val (center, radius) = circle`.
    fn declare_placed(&mut self, node: Node<'t>, given: &Given<'t>, around: &[(Node<'t>, usize)]) {
        if node.kind() == "class_parameter"
            && let Some((list, _)) = around.last()
            && let Some(at) = named_children(*list).iter().position(|part| *part == node)
            && let Some(gives) = self.chain_given(given)
        {
            self.stated.push((
                TypeFact {
                    name: at.to_string(),
                    owner: None,
                    kind: FactKind::Value,
                    gives: gives.encode(),
                },
                node.start_byte(),
            ));
        }
    }

    /// The type the doc comment above `node` gives the variable or field
    /// `name` it declares, in a language whose code need not say it.
    fn documented(&self, node: Node<'t>, name: Node<'t>) -> Option<Given<'t>> {
        if !DOCUMENTS_TYPES.contains(&self.language) {
            return None;
        }
        let doc = documented::before(self.content, node.start_byte())?;
        let name = self.text(name).trim_start_matches('$');
        documented::variable(doc, name, self.language).map(|ty| Source::Typed(ty).into())
    }

    /// `typed`, or the type the doc comment of the function around gives its
    /// parameter `name`, where that says more.
    fn documented_parameter(
        &self,
        typed: Option<Given<'t>>,
        name: Node<'t>,
        around: &[(Node<'t>, usize)],
    ) -> Option<Given<'t>> {
        let says_little = match &typed {
            Some(Given {
                source: Source::Typed(text),
                ..
            }) => documented::says_little(text),
            typed => typed.is_none(),
        };
        if !says_little || !DOCUMENTS_TYPES.contains(&self.language) {
            return typed;
        }
        let documented = || {
            let (function, _) = around.iter().rev().find(|(node, scope)| {
                let scope = self.scopes[*scope];
                scope.kind == ScopeKind::Function && scope.start == node.start_byte()
            })?;
            let doc = documented::before(self.content, function.start_byte())?;
            let name = self.text(name).trim_start_matches(['$', '&']);
            documented::parameter(doc, name, self.language)
        };
        documented().map(|ty| Source::Typed(ty).into()).or(typed)
    }

    /// What C#'s `named.TryGetValue(id, out var cart)` puts in `cart`, the
    /// declaration `node`: one of what the collection holds.
    fn tried(&self, node: Node<'t>) -> Option<Given<'t>> {
        let call = node.parent()?.parent()?.parent()?;
        if call.kind() != "invocation_expression"
            || !extract_called_function_name(call, self.content).starts_with("Try")
        {
            return None;
        }
        let collection = self.object(call)?;
        Some(Given::from(Source::Value(collection)).then(Step::Element))
    }

    /// Bind the name `subject` to the type `ty` from the byte `from` to `to`,
    /// where it was tested to be of it.
    fn narrow(&mut self, subject: Node<'t>, ty: &str, from: usize, to: usize) {
        let is_name = matches!(
            subject.kind(),
            "identifier" | "simple_identifier" | "variable_name"
        );
        let is_type = last_segment(ty.trim()).starts_with(char::is_uppercase)
            && ty.contains(char::is_lowercase);
        if !is_name || !is_type || from >= to {
            return;
        }
        let scope = self.part(from, to, ScopeKind::Block);
        let name = self.text(subject).trim_start_matches('$');
        self.push(name, scope, from, Source::Typed(ty.to_string()).into());
        self.narrowed.push((name, scope));
    }

    /// What the condition of the branch `node` tests the type of, in what is
    /// done when it holds: `cart` of `if isinstance(cart, Cart) and cart.open:`.
    fn declare_tested(&mut self, node: Node<'t>) {
        let field = |name: &str| node.child_by_field_name(name);
        let parts = named_children(node);
        let (condition, holds) =
            if self.language == "python" && node.kind() == "conditional_expression" {
                // `cart.total() if isinstance(cart, Cart) else 0`: the test is
                // written after what it is of.
                (parts.get(1).copied(), parts.first().copied())
            } else {
                let condition = field("condition").or_else(|| parts.first().copied());
                let holds = field("consequence").or_else(|| field("body")).or_else(|| {
                    let after = condition?.end_byte();
                    parts
                        .iter()
                        .find(|part| part.start_byte() >= after)
                        .copied()
                });
                (condition, holds)
            };
        let (Some(condition), Some(holds)) = (condition, holds) else {
            return;
        };
        let mut tests = vec![condition];
        while let Some(test) = tests.pop() {
            let field = |name: &str| test.child_by_field_name(name);
            let parts = named_children(test);
            let between = |left: Node, right: Node| {
                self.content
                    .get(left.end_byte()..right.start_byte())
                    .unwrap_or_default()
                    .trim()
            };
            let tested = match (test.kind(), parts.as_slice()) {
                ("parenthesized_expression", [inner]) => {
                    tests.push(*inner);
                    None
                }
                ("call", _) if self.language == "python" => {
                    let is_test = field("function")
                        .is_some_and(|function| self.text(function) == "isinstance");
                    let arguments = field("arguments").map(named_children).unwrap_or_default();
                    match arguments.as_slice() {
                        [name, ty] if is_test => Some((*name, *ty)),
                        _ => None,
                    }
                }
                ("call", _) if self.language == "ruby" => {
                    let is_test = field("method").is_some_and(|method| {
                        matches!(self.text(method), "is_a?" | "kind_of?" | "instance_of?")
                    });
                    let ty = field("arguments").and_then(|arguments| arguments.named_child(0));
                    field("receiver").zip(ty).filter(|_| is_test)
                }
                // Dart's `cart is Cart`.
                ("type_test_expression", [name, ty]) => ty
                    .named_child(0)
                    .filter(|operator| self.text(*operator) == "is")
                    .and(last_named_child(*ty))
                    .map(|ty| (*name, ty)),
                (_, [left, .., right]) => match between(*left, *right) {
                    "and" | "&&" => {
                        tests.extend([*left, *right]);
                        None
                    }
                    "instanceof" | "is" => Some((*left, *right)),
                    _ => None,
                },
                _ => None,
            };
            if let Some((name, ty)) = tested {
                let from = if holds.start_byte() < test.start_byte() {
                    holds.start_byte()
                } else {
                    ty.end_byte()
                };
                self.narrow(name, self.text(ty), from, holds.end_byte().max(from));
            }
        }
    }

    /// What the parameter `at` of the lambda `lambda` is given: what the method
    /// it is passed to passes it, when that is the call right around it
    /// (`around`).
    fn passed_to(&self, around: &[(Node<'t>, usize)], lambda: Node<'t>, at: usize) -> Given<'t> {
        if self.language == "fsharp" {
            // `List.iter (fun order -> …) orders`: the outermost it is part of.
            let applied = around
                .iter()
                .rev()
                .map(|(node, _)| *node)
                .skip_while(|node| node.kind() == "paren_expression")
                .take_while(|node| node.kind() == "application_expression")
                .last();
            return applied
                .map_or_else(Given::unknown, |applied| Source::Passed(applied, at).into());
        }
        // Dart's grammar reads `(order) => order.total()` as a call of
        // `(order) => order.total`: one that starts with the lambda is in it.
        let outer = around
            .iter()
            .rev()
            .map(|(node, _)| *node)
            .filter(|node| node.start_byte() != lambda.start_byte());
        for node in outer.take(5) {
            let kind = node.kind();
            if matches!(
                kind,
                "call"
                    | "call_expression"
                    | "method_invocation"
                    | "invocation_expression"
                    | "member_call_expression"
            ) {
                return Source::Passed(node, at).into();
            }
            if !(kind.contains("argument") || kind.contains("lambda") || kind == "call_suffix") {
                break;
            }
        }
        Given::unknown()
    }

    /// Record that the function around it returns `value`, unless that is one
    /// given to a call: `orders.map(order => { return order.total; })`.
    fn record_returned(&mut self, value: Node<'t>, around: &[(Node<'t>, usize)]) {
        let function = around
            .iter()
            .rposition(|(_, scope)| self.scopes[*scope].kind == ScopeKind::Function)
            .map(|within| self.scopes[around[within].1])
            .and_then(|scope| {
                around.iter().position(|(node, _)| {
                    node.start_byte() == scope.start && node.end_byte() == scope.end
                })
            });
        let is_given = function
            .and_then(|at| at.checked_sub(1))
            .is_some_and(|outer| {
                let kind = around[outer].0.kind();
                kind.contains("argument") || kind == "call_suffix"
            });
        if !is_given {
            self.returned.push(value);
        }
    }

    /// Note that the type parameter `name` of what `scope` is is a `bound`.
    fn bound(&mut self, name: &'t str, scope: usize, bound: &'t str) {
        self.type_parameters
            .push((name.trim(), scope, telling_bound(bound)));
    }

    /// The function written as the value of the variable `callee` names, one
    /// of the function's own: `let total = |cart: &Cart| cart.total();`.
    pub(super) fn local_function(&self, callee: Node<'t>) -> Option<Node<'t>> {
        if !callee.kind().ends_with("identifier") {
            return None;
        }
        let binding = self.nearest(self.text(callee), callee.start_byte())?;
        let is_own = !matches!(
            self.scopes[binding.scope].kind,
            ScopeKind::File | ScopeKind::Type
        );
        match binding.given.source {
            Source::Value(value)
                if is_own && binding.given.steps.is_empty() && is_lambda(value.kind()) =>
            {
                Some(value)
            }
            _ => None,
        }
    }

    /// The fields without a name of `of`, a Rust struct or an enum's variant,
    /// known by their place: `0`, and `Paid#0` for the variant's.
    fn declare_ordered(&mut self, fields: Node<'t>, of: Node<'t>) {
        let variant = match of.kind() {
            "enum_variant" => match of.child_by_field_name("name") {
                Some(name) => format!("{}#", self.text(name)),
                None => return,
            },
            "struct_item" => String::new(),
            _ => return,
        };
        let mut cursor = fields.walk();
        let types: Vec<Node> = fields.children_by_field_name("type", &mut cursor).collect();
        for (at, ty) in types.into_iter().enumerate() {
            if let Some(gives) = Chain::typed(self.text(ty)) {
                self.stated.push((
                    TypeFact {
                        name: format!("{variant}{at}"),
                        owner: None,
                        kind: FactKind::Value,
                        gives: gives.encode(),
                    },
                    of.start_byte(),
                ));
            }
        }
    }

    /// What a JavaScript module gives under another name than its own:
    /// `export { load as get }`, `export default app`.
    fn declare_exported(&mut self, node: Node<'t>) {
        let mut cursor = node.walk();
        let mut named: Vec<(&str, &str)> = Vec::new();
        let is_default = node
            .children(&mut cursor)
            .any(|child| child.kind() == "default");
        if is_default {
            let name = node
                .child_by_field_name("value")
                .filter(|value| value.kind() == "identifier")
                .or_else(|| {
                    node.child_by_field_name("declaration")?
                        .child_by_field_name("name")
                });
            named.extend(name.map(|name| ("default", self.text(name))));
        }
        for clause in node.named_children(&mut cursor) {
            if clause.kind() != "export_clause" {
                continue;
            }
            let mut specifiers = clause.walk();
            for specifier in clause.named_children(&mut specifiers) {
                if let (Some(name), Some(alias)) = (
                    specifier.child_by_field_name("name"),
                    specifier.child_by_field_name("alias"),
                ) {
                    named.push((self.text(alias), self.text(name)));
                }
            }
        }
        self.say_exported(&named);
    }

    /// What a CommonJS module gives under another name than its own:
    /// `module.exports = Cart`, `exports.get = load`, `module.exports = { get:
    /// load }`.
    fn declare_given_out(&mut self, left: Node<'t>, right: Node<'t>) {
        let mut named: Vec<(&str, &str)> = Vec::new();
        let is_exports = |node: Node| matches!(self.text(node), "exports" | "module.exports");
        if is_exports(left) {
            if right.kind() == "identifier" {
                named.push(("default", self.text(right)));
            } else if right.kind() == "object" {
                let mut cursor = right.walk();
                named.extend(right.named_children(&mut cursor).filter_map(|pair| {
                    let key = pair.child_by_field_name("key")?;
                    let value = pair.child_by_field_name("value")?;
                    (value.kind() == "identifier").then(|| (self.text(key), self.text(value)))
                }));
            }
        } else if let Some(name) = left.child_by_field_name("property")
            && left.child_by_field_name("object").is_some_and(is_exports)
            && right.kind() == "identifier"
        {
            named.push((self.text(name), self.text(right)));
        }
        named.retain(|(alias, name)| alias != name);
        self.say_exported(&named);
    }

    /// Record that the module gives the file's `name` as `alias`, for each of
    /// `named`.
    fn say_exported(&mut self, named: &[(&str, &str)]) {
        for &(alias, name) in named {
            let mut say = |kind: FactKind, gives: Option<Chain>| {
                self.exported.extend(gives.map(|gives| TypeFact {
                    name: alias.to_string(),
                    owner: None,
                    kind,
                    gives: gives.encode(),
                }));
            };
            if name.starts_with(char::is_uppercase) {
                say(FactKind::Alias, Chain::typed(name));
            } else {
                say(FactKind::Value, Chain::name(name));
                say(
                    FactKind::Function,
                    Chain::name(name).and_then(|name| name.then(Step::Call)),
                );
            }
        }
    }

    /// Record that the type around the byte `at` has `gives` as its `kind`.
    fn state(&mut self, kind: FactKind, gives: String, at: usize) {
        let gives = if kind == FactKind::Type {
            gives
        } else {
            match Chain::typed(&gives) {
                Some(chain) => chain.encode(),
                None => return,
            }
        };
        self.stated.push((
            TypeFact {
                name: String::new(),
                owner: None,
                kind,
                gives,
            },
            at,
        ));
    }

    /// Go's `var a, b Cart`, `cart, err := load()`, `for i, order := range orders`.
    fn declare_go(&mut self, node: Node<'t>, scope: usize) {
        let list = |list: Node<'t>| -> Vec<Node<'t>> {
            if list.kind() == "expression_list" {
                let mut cursor = list.walk();
                list.named_children(&mut cursor).collect()
            } else {
                vec![list]
            }
        };
        let mut cursor = node.walk();
        let names: Vec<Node> = match node.child_by_field_name("left") {
            Some(left) => list(left),
            None => node.children_by_field_name("name", &mut cursor).collect(),
        };
        let values = node
            .child_by_field_name("right")
            .or_else(|| node.child_by_field_name("value"))
            .map(list)
            .unwrap_or_default();
        let typed = self.declared_type(node);
        for (at, name) in names.iter().enumerate() {
            let given = if let Some(typed) = &typed {
                typed.clone()
            } else if node.kind() == "range_clause" {
                match (values.first(), at) {
                    (Some(value), 1) => Given::from(Source::Value(*value)).then(Step::Element),
                    _ => Given::unknown(),
                }
            } else if values.len() == names.len() {
                Source::Value(values[at]).into()
            } else {
                values.first().map_or_else(Given::unknown, |value| {
                    let given = Given::from(Source::Value(*value));
                    // `cart, ok := carts[id]`, `cart, ok := found.(Cart)`.
                    match value.kind() {
                        "index_expression" | "type_assertion_expression" | "unary_expression" => {
                            if at == 0 {
                                given
                            } else {
                                Given::unknown()
                            }
                        }
                        _ => given.then(Step::Part(at)),
                    }
                })
            };
            self.bind(*name, scope, node.end_byte(), given);
        }
    }

    /// A property: its name, its type, and its value or what its getter gives.
    fn declare_property(&mut self, node: Node<'t>, scope: usize) {
        match self.language {
            "kotlin" => {
                let children = children_and_fields(node);
                let Some(at) = children.iter().position(|(child, _)| {
                    matches!(
                        child.kind(),
                        "variable_declaration" | "multi_variable_declaration"
                    )
                }) else {
                    return;
                };
                let declared = children[at].0;
                let value = children[at + 1..]
                    .iter()
                    .map(|(child, _)| *child)
                    .skip_while(|child| child.kind() != "=")
                    .find(Node::is_named);
                let given = self.given(declared, value);
                self.bind_pattern(declared, scope, node.end_byte(), &given);
            }
            "swift" => {
                let Some(name) = node.child_by_field_name("name") else {
                    return;
                };
                let given = self.given(node, node.child_by_field_name("value"));
                self.bind_pattern(name, scope, node.end_byte(), &given);
            }
            "objc" | "objective_c" => {
                let mut cursor = node.walk();
                if let Some(declaration) = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "struct_declaration")
                {
                    self.declare_objc(declaration, scope);
                }
            }
            "php" => {
                let given = self.given(node, None);
                let mut cursor = node.walk();
                for element in node.named_children(&mut cursor) {
                    if element.kind() == "property_element"
                        && let Some(name) = element.child_by_field_name("name")
                    {
                        let given =
                            match (&given.source, element.child_by_field_name("default_value")) {
                                (Source::Unknown, Some(value)) => Source::Value(value).into(),
                                _ => given.clone(),
                            };
                        let says_little = match &given.source {
                            Source::Typed(text) => documented::says_little(text),
                            _ => true,
                        };
                        let given = says_little
                            .then(|| self.documented(node, name))
                            .flatten()
                            .unwrap_or(given);
                        self.bind(name, scope, node.end_byte(), given);
                    }
                }
            }
            _ => {
                if let Some(name) = node.child_by_field_name("name") {
                    let given = self.given(node, node.child_by_field_name("value"));
                    self.bind(name, scope, node.end_byte(), given);
                }
            }
        }
    }

    /// An Objective-C property's or instance variable's `Cart *cart`.
    fn declare_objc(&mut self, declaration: Node<'t>, scope: usize) {
        let Some(ty) = declaration.named_child(0) else {
            return;
        };
        let given: Given = Source::Typed(self.text(ty).to_string()).into();
        let mut cursor = declaration.walk();
        for declarator in declaration.named_children(&mut cursor).skip(1) {
            if let Some(name) = innermost_name(declarator) {
                self.bind(name, scope, declaration.end_byte(), given.clone());
            }
        }
    }

    /// What a C-family declaration, field, parameter or range loop declares:
    /// a name at the bottom of each of its declarators.
    fn declare_c(&mut self, node: Node<'t>, scope: usize) {
        let typed = self.declared_type(node);
        let ranged = node.child_by_field_name("right");
        let mut cursor = node.walk();
        let declarators: Vec<Node> = node
            .children_by_field_name("declarator", &mut cursor)
            .collect();
        for declarator in declarators {
            let mut at = declarator;
            let mut value = None;
            let mut listed = false;
            loop {
                match at.kind() {
                    // A function's declaration binds no value.
                    "function_declarator" => break,
                    "init_declarator" => value = at.child_by_field_name("value"),
                    "array_declarator" => listed = true,
                    "identifier" | "field_identifier" => break,
                    // `auto [cart, order] = pair;`
                    "structured_binding_declarator" => break,
                    _ => {}
                }
                match at.child_by_field_name("declarator").or_else(|| {
                    at.kind()
                        .ends_with("_declarator")
                        .then(|| last_named_child(at))
                        .flatten()
                }) {
                    Some(inner) => at = inner,
                    None => break,
                }
            }
            if !matches!(
                at.kind(),
                "identifier" | "field_identifier" | "structured_binding_declarator"
            ) {
                continue;
            }
            let mut given = match (&typed, ranged, value) {
                (Some(typed), ..) => typed.clone(),
                (None, Some(ranged), _) => Given::from(Source::Value(ranged)).then(Step::Element),
                (None, None, Some(value)) => Source::Value(value).into(),
                _ => Given::unknown(),
            };
            if listed {
                given = given.then(Step::Listed);
            }
            let from = ranged.map_or(node.end_byte(), |ranged| ranged.end_byte());
            self.bind_pattern(at, scope, from, &given);
        }
    }

    /// What an assignment gives a name, where that declares it, or a member
    /// of the object it is in: `self.cart = Cart()`.
    fn declare_assigned(&mut self, node: Node<'t>, scope: usize) {
        let (Some(left), right) = (
            node.child_by_field_name("left"),
            node.child_by_field_name("right"),
        ) else {
            return;
        };
        if let Some(right) = right
            && language_family(self.language) == "javascript"
        {
            self.declare_given_out(left, right);
        }
        let typed = self.declared_type(node).or_else(|| {
            let name = member_name(left).unwrap_or(left);
            self.documented(node, name)
        });
        if right.is_none() && typed.is_none() {
            return;
        }
        let given = typed.unwrap_or_else(|| {
            right.map_or_else(Given::unknown, |value| Source::Value(value).into())
        });
        if left.kind() == "instance_variable" {
            self.assigned.push((self.text(left), given, node));
            return;
        }
        if let Some(member) = member_name(left) {
            let object = left.child(0).map_or("", |object| self.text(object));
            if matches!(object.trim(), "self" | "this" | "$this" | "Me") {
                self.assigned
                    .push((self.text(member).trim_start_matches('$'), given, node));
            }
            return;
        }
        if assigning_declares(self.language) {
            self.bind_pattern(left, scope, node.end_byte(), &given);
            return;
        }
        // `let cart; cart = new Cart();`: what a name declared with nothing
        // is given first.
        let name = self.text(left);
        let at = self.names.iter().rposition(|(bound, binding)| {
            *bound == name && {
                let scope = self.scopes[binding.scope];
                scope.start <= left.start_byte() && left.end_byte() <= scope.end
            }
        });
        if let Some(at) = at
            && let binding = &mut self.names[at].1
            && matches!(binding.given.source, Source::Unknown)
            && binding.given.steps.is_empty()
            && !matches!(self.scopes[binding.scope].kind, ScopeKind::Function)
        {
            binding.given = given;
        }
    }

    /// Ruby's `attr_reader :cart`, a method that gives `@cart`.
    fn declare_readers(&mut self, node: Node<'t>, scope: usize) {
        let method = node
            .child_by_field_name("method")
            .map_or("", |method| self.text(method));
        if self.scopes[scope].kind != ScopeKind::Type
            || !matches!(method, "attr_reader" | "attr_accessor")
        {
            return;
        }
        let Some(arguments) = node.child_by_field_name("arguments") else {
            return;
        };
        let mut cursor = arguments.walk();
        for symbol in arguments.named_children(&mut cursor) {
            let name = self.text(symbol).trim_start_matches(':');
            if let Some(gives) = Chain::own().then(Step::Member(format!("@{name}"))) {
                self.stated.push((
                    TypeFact {
                        name: name.to_string(),
                        owner: None,
                        kind: FactKind::Value,
                        gives: gives.encode(),
                    },
                    symbol.start_byte(),
                ));
            }
        }
    }

    /// The parameters a generic type or function declares, each with its
    /// bound: `<T: Shape, U>`, `[T <: Shape]`, `<T extends Shape>`.
    fn declare_type_parameters(
        &mut self,
        node: Node<'t>,
        scope: usize,
        around: &[(Node<'t>, usize)],
    ) {
        // A C++ template's hold in what follows it.
        let scope = if node.kind() == "template_parameter_list" {
            let Some((template, _)) = around.last() else {
                return;
            };
            self.scopes.push(Scope {
                start: template.start_byte(),
                end: template.end_byte(),
                kind: ScopeKind::Block,
            });
            self.templates.insert(self.scopes.len() - 1);
            self.scopes.len() - 1
        } else {
            scope
        };
        let list = self
            .text(node)
            .trim()
            .trim_matches(['<', '>', '[', ']', '(', ')']);
        let mut names = Vec::new();
        for parameter in crate::parser::typing::written::split_top(list, ',') {
            let parameter = parameter.split('=').next().unwrap_or_default().trim();
            let parameter = parameter
                .strip_prefix("Of ")
                .unwrap_or(parameter)
                .trim_start_matches(['+', '-', '\'']);
            let (name, bound) = [" extends ", "<:", ":", " As "]
                .iter()
                .find_map(|between| parameter.split_once(between))
                .map_or((parameter, None), |(name, bound)| {
                    (name, Some(bound.trim()))
                });
            let words: Vec<&str> = name.split_whitespace().collect();
            // `typename T`, `in T`; Go's `T any`, `K comparable`.
            let (name, bound) = match words.as_slice() {
                [name, bound] if self.language == "go" => (*name, Some(*bound)),
                [.., name] => (*name, bound),
                [] => continue,
            };
            let bound = bound.and_then(telling_bound);
            self.type_parameters.push((name, scope, bound));
            names.push(name);
        }
        if around
            .last()
            .is_some_and(|(_, around)| self.scopes[*around].kind == ScopeKind::Type)
            || node.kind() == "template_parameter_list"
        {
            let at = around.last().map_or(node, |(node, _)| *node);
            self.state(FactKind::Type, names.join(","), at.start_byte());
        }
    }

    /// What a loop gives its variables: an element of what it goes through.
    fn declare_loop(&mut self, node: Node<'t>, scope: usize) {
        let field = |name: &str| node.child_by_field_name(name);
        let named = |kinds: &[&str]| {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .find(|child| kinds.contains(&child.kind()))
        };
        // Its names, and what it goes through.
        let (names, through) = match (self.language, node.kind()) {
            ("php", _) => {
                // `foreach ($orders as $id => $order)`.
                let mut cursor = node.walk();
                let parts: Vec<Node> = node.named_children(&mut cursor).take(2).collect();
                let [through, names] = parts[..] else {
                    return;
                };
                let names = if names.kind() == "pair" {
                    if let Some(key) = names.named_child(0) {
                        self.bind(key, scope, through.end_byte(), Given::unknown());
                    }
                    last_named_child(names)
                } else {
                    Some(names)
                };
                (names, Some(through))
            }
            ("kotlin", _) => (
                named(&["variable_declaration", "multi_variable_declaration"]),
                node.named_child(1),
            ),
            ("scala", "enumerator") => (node.named_child(0), last_named_child(node)),
            // F#'s `for order in orders do`, not its `for i = 0 to 9 do`.
            ("fsharp", _) => {
                let parts = named_children(node);
                let [names, through, ..] = parts.as_slice() else {
                    return;
                };
                let between = self.content.get(names.end_byte()..through.start_byte());
                (
                    Some(*names),
                    between
                        .is_some_and(|text| text.trim() == "in")
                        .then_some(*through),
                )
            }
            // The grammar reads the type of `For Each item As Order In orders`
            // as the variable, and the variable as an error before it.
            ("vb_net", _) => (
                named(&["ERROR"])
                    .filter(|error| {
                        Some(error.end_byte()) <= field("variable").map(|v| v.start_byte())
                    })
                    .and_then(|error| error.named_child(0))
                    .or_else(|| field("variable")),
                field("collection"),
            ),
            // Objective-C's `for (Order *order in orders)`.
            ("objc" | "objective_c", "for_statement") if field("type").is_some() => {
                let parts = named_children(node);
                let [_, names, through, ..] = parts.as_slice() else {
                    return;
                };
                (innermost_name(*names), Some(*through))
            }
            _ => (
                ["left", "pattern", "item", "variable", "name"]
                    .into_iter()
                    .find_map(field),
                ["right", "value", "collection"].into_iter().find_map(field),
            ),
        };
        let (Some(names), Some(through)) = (names, through) else {
            return;
        };
        // Ruby has what it goes through in an `in`.
        let through = if through.kind() == "in" {
            through.named_child(0).unwrap_or(through)
        } else {
            through
        };
        let from = through.end_byte();
        // JavaScript's `in` goes through the names of the keys.
        if field("operator").is_some_and(|operator| self.text(operator) == "in") {
            self.bind_pattern(names, scope, from, &Given::unknown());
            return;
        }
        let typed = match self.language {
            "kotlin" => self.declared_type(names),
            // The grammar loses the type of `For Each order As Order In orders`.
            "vb_net" => self
                .content
                .get(names.end_byte()..through.start_byte())
                .filter(|between| {
                    between
                        .trim_start()
                        .get(..3)
                        .is_some_and(|word| word.eq_ignore_ascii_case("as "))
                })
                .map(|between| Source::Typed(vb_type(between)).into()),
            _ => self.declared_type(node),
        };
        if let Some(typed) =
            typed.filter(|typed| !matches!(&typed.source, Source::Typed(ty) if ty == "id"))
        {
            self.bind_pattern(names, scope, from, &typed);
            return;
        }
        let each = |value: Node<'t>| Given::from(Source::Value(value)).then(Step::Element);
        // Python's `for i, order in enumerate(orders)`, and `zip`.
        if self.language == "python"
            && let Some(called) = through
                .child_by_field_name("function")
                .map(|called| self.text(called))
            && let Some(arguments) = through.child_by_field_name("arguments")
            && matches!(names.kind(), "pattern_list" | "tuple_pattern")
            && matches!(called, "enumerate" | "zip")
        {
            let first = usize::from(called == "enumerate");
            let mut cursor = names.walk();
            let names: Vec<Node> = names.named_children(&mut cursor).collect();
            for (at, name) in names.into_iter().enumerate() {
                let given = at
                    .checked_sub(first)
                    .and_then(|at| arguments.named_child(u32::try_from(at).ok()?))
                    .map_or_else(Given::unknown, each);
                self.bind_pattern(name, scope, from, &given);
            }
            return;
        }
        self.bind_pattern(names, scope, from, &each(through));
        if around_is_comprehension(node) {
            for (_, binding) in self.names.iter_mut().rev() {
                if binding.from != from {
                    break;
                }
                binding.anywhere = true;
            }
        }
    }

    /// A function's or a lambda's parameter: of the type it writes, the
    /// default it has, or what the call the lambda is given to passes it.
    fn declare_parameter(&mut self, node: Node<'t>, scope: usize, around: &[(Node<'t>, usize)]) {
        let field = |name: &str| node.child_by_field_name(name);
        // A list of parameters is no parameter.
        if node.kind().ends_with("parameters")
            || node.kind().ends_with("parameter_list")
            || matches!(node.kind(), "class_parameters" | "type_parameter")
            || node.kind().starts_with("type_parameter")
        {
            return;
        }
        let is_name = |node: &Node| {
            matches!(
                node.kind(),
                "identifier"
                    | "simple_identifier"
                    | "variable_name"
                    | "identifier_pattern"
                    | "long_identifier"
            )
        };
        let name = if is_name(&node)
            || matches!(
                node.kind(),
                "object_pattern" | "variable_declaration" | "implicit_parameter"
            ) {
            Some(node)
        } else {
            field("name")
                .filter(|_| self.language != "swift" || node.kind() == "lambda_parameter")
                .or_else(|| field("pattern"))
                .or_else(|| field("left"))
                .or_else(|| field("declarator"))
                .or_else(|| {
                    // Swift's `with order: Order` has two names, the second
                    // its own; Kotlin's and Python's are in no field.
                    let mut cursor = node.walk();
                    let mut names = node
                        .named_children(&mut cursor)
                        .filter(is_name)
                        .collect::<Vec<_>>();
                    if self.language == "swift" {
                        names.pop()
                    } else {
                        names.into_iter().next()
                    }
                })
                .or_else(|| last_named_child(node).filter(|_| node.kind() == "spread_parameter"))
        };
        let Some(name) = name else { return };
        let typed = if self.language == "swift" {
            let mut cursor = node.walk();
            node.named_children(&mut cursor)
                .filter(|child| child.kind().ends_with("_type"))
                .last()
                .map(|ty| Given::from(Source::Typed(self.text(ty).to_string())))
        } else {
            self.declared_type(node)
        };
        let typed = self.documented_parameter(typed, name, around);
        let value = ["value", "default_value", "right"]
            .into_iter()
            .find_map(field)
            .filter(|value| !self.is_nothing(*value));
        let given = match (typed, value) {
            (Some(mut typed), _) => {
                let several = matches!(
                    node.kind(),
                    "spread_parameter" | "variadic_parameter" | "variadic_parameter_declaration"
                ) || (self.language == "kotlin"
                    && node
                        .prev_named_sibling()
                        .is_some_and(|before| self.text(before).contains("vararg")))
                    || (self.language == "swift" && self.text(node).trim_end().ends_with("..."));
                if several {
                    typed = typed.then(Step::Listed);
                }
                typed
            }
            (None, Some(value)) => Source::Value(value).into(),
            (None, None) => {
                // Which of the lambda's parameters it is.
                let at = around.last().map_or(0, |(list, _)| {
                    let mut cursor = list.walk();
                    list.named_children(&mut cursor)
                        .position(|child| child == node)
                        .unwrap_or(0)
                });
                around
                    .iter()
                    .rposition(|(node, _)| is_lambda(node.kind()))
                    .filter(|lambda| around.len() - lambda <= 4)
                    .map_or_else(Given::unknown, |lambda| {
                        self.passed_to(&around[..lambda], around[lambda].0, at)
                    })
            }
        };
        // TypeScript's `constructor(private cart: Cart)`, PHP's
        // `__construct(private Cart $cart)`: a field as well.
        let is_field = node.kind() == "property_promotion_parameter"
            || (matches!(node.kind(), "required_parameter" | "optional_parameter")
                && node.child(0).is_some_and(|first| {
                    matches!(
                        first.kind(),
                        "accessibility_modifier" | "readonly" | "override_modifier"
                    )
                }));
        self.declare_placed(node, &given, around);
        let is_lambdas = around
            .iter()
            .rev()
            .take(3)
            .any(|(node, _)| is_lambda(node.kind()));
        if !is_lambdas && let Source::Typed(text) = &given.source {
            self.taken.push((text.clone(), node.start_byte()));
        }
        if is_field {
            self.assigned
                .push((self.text(name).trim_start_matches('$'), given.clone(), node));
        }
        self.bind_pattern(name, scope, name.start_byte(), &given);
    }

    /// Bind each name `pattern` takes from `given`.
    fn bind_pattern(&mut self, pattern: Node<'t>, scope: usize, from: usize, given: &Given<'t>) {
        let children = |node: Node<'t>| -> Vec<Node<'t>> {
            let mut cursor = node.walk();
            node.named_children(&mut cursor).collect()
        };
        match pattern.kind() {
            "tuple_pattern"
            | "pattern_list"
            | "expression_list"
            | "left_assignment_list"
            | "array_pattern"
            | "multi_variable_declaration"
            | "tuple"
            | "list_pattern"
            | "structured_binding_declarator"
            | "destructured_left_assignment" => {
                for (at, part) in placed_parts(pattern) {
                    self.bind_pattern(part, scope, from, &given.then(Step::Part(at)));
                }
            }
            "object_pattern" => {
                for part in children(pattern) {
                    match part.kind() {
                        "shorthand_property_identifier_pattern" => {
                            let member = Step::Member(self.text(part).to_string());
                            self.bind(part, scope, from, given.then(member));
                        }
                        "pair_pattern" => {
                            let (Some(key), Some(value)) = (
                                part.child_by_field_name("key"),
                                part.child_by_field_name("value"),
                            ) else {
                                continue;
                            };
                            let member = Step::Member(self.text(key).to_string());
                            self.bind_pattern(value, scope, from, &given.then(member));
                        }
                        "object_assignment_pattern" => {
                            if let Some(name) = part.child_by_field_name("left") {
                                let member = Step::Member(self.text(name).to_string());
                                self.bind(name, scope, from, given.then(member));
                            }
                        }
                        _ => self.bind_pattern(part, scope, from, &Given::unknown()),
                    }
                }
            }
            // Rust's `Cart { items, owner: who }`, `Payment::Failed { why }`.
            "struct_pattern" => {
                let ty = pattern
                    .child_by_field_name("type")
                    .map_or("", |ty| self.text(ty));
                let variant = variant_of(ty);
                let given: Given =
                    Source::Typed(variant.map_or(ty, |(ty, _)| ty).to_string()).into();
                let variant = variant.map_or_else(String::new, |(_, name)| format!("{name}#"));
                for part in children(pattern) {
                    if part.kind() != "field_pattern" {
                        continue;
                    }
                    let Some(name) = part.child_by_field_name("name") else {
                        continue;
                    };
                    let member = given.then(Step::Member(format!("{variant}{}", self.text(name))));
                    match part.child_by_field_name("pattern") {
                        Some(inner) => self.bind_pattern(inner, scope, from, &member),
                        None => self.bind(name, scope, from, member),
                    }
                }
            }
            // `Some(cart)`, `Ok(cart)`: what is held; `Payment::Paid(receipt)`:
            // what the variant has there.
            "tuple_struct_pattern"
            | "case_class_pattern"
            | "constructor_pattern"
            | "identifier_pattern"
                if pattern.kind() != "identifier_pattern" || pattern.named_child_count() > 1 =>
            {
                let parts = children(pattern);
                let held = parts.first().is_some_and(|name| {
                    matches!(
                        last_segment(self.text(*name)),
                        "Some" | "Ok" | "Success" | "Right" | "ValueSome"
                    )
                });
                let name = parts.first().map_or("", |name| self.text(*name));
                let (of, variant) = match variant_of(name) {
                    Some((ty, variant)) => (Source::Typed(ty.to_string()).into(), variant),
                    None => (given.clone(), name),
                };
                let ty = name;
                for (at, part) in parts.into_iter().skip(1).enumerate() {
                    let inner = if held {
                        given.then(Step::Unwrapped)
                    } else if self.language == "rust" {
                        of.then(Step::Member(format!("{variant}#{at}")))
                    } else if self.language == "scala" {
                        Given::from(Source::Typed(ty.to_string()))
                            .then(Step::Member(at.to_string()))
                    } else {
                        Given::unknown()
                    };
                    self.bind_pattern(part, scope, from, &inner);
                }
            }
            "typed_pattern" | "parameter_declaration" => {
                let typed = self.given(pattern, None);
                if let Some(name) = pattern
                    .child_by_field_name("pattern")
                    .or_else(|| pattern.named_child(0))
                {
                    self.bind_pattern(name, scope, from, &typed);
                }
            }
            "rest_pattern"
            | "spread_parameter"
            | "splat_parameter"
            | "list_splat_pattern"
            | "dictionary_splat_pattern" => {
                if let Some(name) = innermost_name(pattern) {
                    self.bind(name, scope, from, given.clone());
                }
            }
            "reference_pattern"
            | "ref_pattern"
            | "mut_pattern"
            | "pattern"
            | "as_pattern_target"
            | "match_pattern"
            | "parenthesized_pattern"
            | "variable_declaration"
            | "value_declaration_left"
            | "identifier_pattern"
            | "long_identifier_or_op"
            | "long_identifier"
            | "exception_variable"
            | "paren_pattern"
            | "implicit_parameter"
            | "assignment_pattern"
            | "variable_declarator" => {
                let first = pattern
                    .child_by_field_name("left")
                    .or_else(|| pattern.child_by_field_name("name"))
                    .or_else(|| pattern.child_by_field_name("bound_identifier"))
                    .or_else(|| {
                        children(pattern)
                            .into_iter()
                            .find(|part| part.kind() != "mutable_specifier")
                    });
                match first {
                    Some(first) => self.bind_pattern(first, scope, from, given),
                    None => self.bind(pattern, scope, from, given.clone()),
                }
            }
            kind if kind.ends_with("identifier") || kind == "variable_name" => {
                self.bind(pattern, scope, from, given.clone());
            }
            // Any other pattern: its names, of what is not told.
            _ => {
                if member_name(pattern).is_some() {
                    return;
                }
                for part in children(pattern) {
                    self.bind_pattern(part, scope, from, &Given::unknown());
                }
            }
        }
    }

    /// What `name` stands for at the byte `at`: the nearest binding of it that
    /// holds there.
    pub(super) fn lookup(&self, name: &str, at: usize) -> Bound {
        self.nearest(name, at)
            .map_or(Bound::Free, |binding| Bound::Here(self.value_of(binding)))
    }

    fn nearest(&self, name: &str, at: usize) -> Option<&Binding<'t>> {
        let name = name.trim_start_matches('$');
        let sees_fields = sees_own_fields(self.language);
        let holding = |index: &&usize| {
            let binding = &self.names[**index].1;
            let scope = self.scopes[binding.scope];
            (binding.from <= at || binding.anywhere)
                && scope.start <= at
                && at < scope.end.max(scope.start + 1)
                && (sees_fields || scope.kind != ScopeKind::Type)
        };
        self.by_name
            .get(name)
            .into_iter()
            .flatten()
            .filter(holding)
            .max_by_key(|index| {
                let binding = &self.names[**index].1;
                let scope = self.scopes[binding.scope];
                // The innermost scope; in it, the last bound before, else the
                // first bound after.
                let before = binding.from <= at;
                (
                    scope.start,
                    std::cmp::Reverse(scope.end),
                    before,
                    if before {
                        binding.from
                    } else {
                        usize::MAX - binding.from
                    },
                )
            })
            .map(|&index| &self.names[index].1)
    }

    /// Whether `name` is a parameter or a variable of the function around the
    /// byte `at`.
    pub(super) fn binds_locally(&self, name: &str, at: usize) -> bool {
        self.nearest(name, at).is_some_and(|binding| {
            matches!(
                self.scopes[binding.scope].kind,
                ScopeKind::Function | ScopeKind::Block
            )
        })
    }

    /// Whether calling `name` at `node` calls what a parameter or a variable
    /// of the function around holds. `is_function` tells whether the file has
    /// a function of that name, which a variable given one may be.
    pub(super) fn is_called_value(
        &self,
        name: &str,
        node: Node<'t>,
        is_function: impl Fn() -> bool,
    ) -> bool {
        // Java and Ruby find a method, whatever variable has its name.
        if matches!(self.language, "java" | "ruby") {
            return false;
        }
        if self.language == "php" {
            return self.text(node).starts_with('$');
        }
        let Some(binding) = self.nearest(name, node.start_byte()) else {
            return false;
        };
        if matches!(
            self.scopes[binding.scope].kind,
            ScopeKind::File | ScopeKind::Type
        ) {
            return false;
        }
        let holds_function = match &binding.given.source {
            Source::Value(value) => is_lambda(value.kind()),
            Source::Typed(text) => text.contains("->") || text.contains("=>"),
            _ => false,
        };
        // A Kotlin variable is called only when it holds a function.
        if self.language == "kotlin" && !holds_function {
            return false;
        }
        !(holds_function && is_function())
    }

    /// The value of `binding`; `None` when the file does not tell it, or it
    /// is given itself.
    fn value_of(&self, binding: &Binding<'t>) -> Option<Chain> {
        if let Some(chain) = binding.chain.get() {
            return chain.clone();
        }
        if binding.reading.replace(true) {
            return None;
        }
        let chain = self.chain_given(&binding.given);
        binding.reading.set(false);
        binding.chain.get_or_init(|| chain).clone()
    }

    fn chain_given(&self, given: &Given<'t>) -> Option<Chain> {
        let mut chain = match &given.source {
            Source::Typed(text) => Chain::typed(text)?,
            Source::Value(value) => self.chain(*value)?,
            Source::Passed(call, at) => self.passed(*call, *at)?,
            Source::Unknown => return None,
        };
        for step in &given.steps {
            chain = chain.then(step.clone())?;
        }
        Some(chain)
    }

    /// The type `text` writes at the byte `at`, when it is a parameter of the
    /// type or function around: its bound, if it has one.
    pub(super) fn type_parameter(&self, text: &str, at: usize) -> Option<Option<&'t str>> {
        self.type_parameters
            .iter()
            .filter(|(name, scope, _)| {
                let scope = self.scopes[*scope];
                *name == text && scope.start <= at && at < scope.end
            })
            .max_by_key(|(_, scope, bound)| (self.scopes[*scope].start, bound.is_some()))
            .map(|(_, _, bound)| *bound)
    }

    /// What the file's own names give, wherever they are used: its types with
    /// their parameters, its variables and constants, its types' fields, and
    /// its functions, whose declared or returned types say what calling one
    /// gives. `owner` tells the type the code at a node belongs to, and
    /// `function` the function it is in, when that declares no type.
    pub(super) fn facts(&self, entities: &[Entity], extents: &Extents) -> Vec<TypeFact> {
        let by_id: HashMap<Uuid, &Entity> = entities.iter().map(|e| (e.id(), e)).collect();
        let at_byte =
            |at: usize| -> Option<&Entity> { by_id.get(&extents.at(self.position(at))?).copied() };
        // The type the code at a byte is in.
        let type_at = |at: usize| -> Option<String> {
            let entity = at_byte(at)?;
            if entity.is_type_definition() || matches!(entity, Entity::TypeAlias(_)) {
                return Some(entity.name().to_string());
            }
            // Ruby's modules have members, as its classes do.
            if self.language == "ruby" && matches!(entity, Entity::Module(_)) {
                return Some(entity.name().to_string());
            }
            entity_owner(entity).map(str::to_string)
        };
        let documents = DOCUMENTS_TYPES.contains(&self.language);
        let doc_of = |location: &crate::entities::SourceLocation| {
            let line = usize::try_from(location.start_line).ok()?.checked_sub(1)?;
            documented::before(self.content, *self.lines.get(line)?)
        };
        // What a function's doc comment says it returns, where its code says
        // less.
        let documented_return = |function: &crate::entities::Function| {
            let says_little = function
                .return_type
                .as_deref()
                .is_none_or(|ty| documented::says_little(ty.trim_start_matches(':').trim()));
            (documents && says_little)
                .then(|| documented::returned(doc_of(&function.location)?, self.language))
                .flatten()
        };
        // The type one is a member of; what a function's own is of has no name.
        let member_of = |entity: &Entity| match self.within(entity) {
            Within::Type(_, name) => name,
            Within::Local(_) => Some(UNNAMED.to_string()),
            // Ruby's modules are named through as its classes are.
            Within::File(path) if self.language == "ruby" && !path.is_empty() => {
                Some(last_segment(&path).to_string())
            }
            Within::File(_) => None,
        };
        let mut facts = Vec::new();
        // The namespaces the file opens, which its types are named through.
        if matches!(self.language, "cpp" | "cuda") {
            for (scope, name) in &self.called {
                if self.scopes[*scope].kind == ScopeKind::File {
                    facts.push(TypeFact {
                        name: last_segment(name).to_string(),
                        owner: None,
                        kind: FactKind::Module,
                        gives: String::new(),
                    });
                }
            }
        }
        let mut parameters: HashMap<String, String> = HashMap::new();
        for (fact, at) in &self.stated {
            let Some(owner) = type_at(*at) else { continue };
            match fact.kind {
                FactKind::Type => {
                    parameters.insert(owner, fact.gives.clone());
                }
                FactKind::Supertype => facts.push(TypeFact {
                    name: owner,
                    ..fact.clone()
                }),
                _ => facts.push(TypeFact {
                    owner: Some(owner),
                    ..fact.clone()
                }),
            }
        }
        facts.extend(self.exported.iter().cloned());
        // What a type's parameters are bound to: `impl<M: Matcher> Core<M>`.
        for (name, scope, bound) in &self.type_parameters {
            let scope = self.scopes[*scope];
            if scope.kind == ScopeKind::Type
                && let Some(gives) = bound.and_then(Chain::typed)
                && let Some(owner) = type_at(scope.start)
            {
                facts.push(TypeFact {
                    name: (*name).to_string(),
                    owner: Some(owner),
                    kind: FactKind::Alias,
                    gives: gives.encode(),
                });
            }
        }
        // What a function passes those given to it: `f: impl Fn(&Order)`.
        for (ty, at) in &self.taken {
            let ty = match self.type_parameter(ty, *at) {
                Some(Some(bound)) => bound,
                _ => ty.as_str(),
            };
            let passed = crate::parser::typing::written::passed_by(ty, self.language);
            if passed.is_empty() {
                continue;
            }
            let Some(Entity::Function(function)) = at_byte(*at) else {
                continue;
            };
            for (place, ty) in passed.iter().enumerate() {
                if let Some(gives) = self.typed_as(ty, *at) {
                    facts.push(TypeFact {
                        name: format!("{}&{place}", function.name),
                        owner: function.parent_class.clone(),
                        kind: FactKind::Function,
                        gives: gives.encode(),
                    });
                }
            }
        }
        if matches!(self.language, "javascript" | "typescript" | "tsx") {
            self.declare_objects(entities, &mut facts);
        }
        for entity in entities {
            match entity {
                Entity::Function(function) => {
                    let documented = documented_return(function);
                    if let Some(gives) = documented.as_ref().or(function.return_type.as_ref())
                        && let Some(chain) = Chain::typed(gives)
                    {
                        facts.push(TypeFact {
                            name: function.name.clone(),
                            owner: function.parent_class.clone(),
                            kind: FactKind::Function,
                            gives: chain.encode(),
                        });
                    }
                    // C#'s `this Cart cart` makes it a member of `Cart`.
                    if self.language == "c_sharp"
                        && let Some(first) = function.parameters.as_deref().and_then(|list| {
                            list.trim_start_matches('(').trim().strip_prefix("this ")
                        })
                        && let Some((ty, _)) = crate::parser::typing::written::split_top(
                            first.trim_end_matches(')'),
                            ',',
                        )[0]
                        .trim()
                        .rsplit_once(' ')
                        && let Some(chain) = Chain::typed(ty)
                    {
                        facts.push(TypeFact {
                            name: function.name.clone(),
                            owner: function.parent_class.clone(),
                            kind: FactKind::Extension,
                            gives: chain.encode(),
                        });
                    }
                }
                Entity::TypeAlias(alias) => {
                    // One in a type or a trait's implementation is that one's.
                    let owner = member_of(entity).filter(|owner| *owner != alias.name);
                    let mut say = |kind: FactKind, gives: Option<String>| {
                        facts.extend(gives.map(|gives| TypeFact {
                            name: alias.name.clone(),
                            owner: owner.clone(),
                            kind,
                            gives,
                        }));
                    };
                    let stands_for = alias.aliased_type.trim();
                    let of = |text: &str| Chain::typed(text).map(|chain| chain.encode());
                    let parts = crate::parser::typing::written::split_top(stands_for, '&');
                    if self.language == "go" && !names_another(&alias.body, &alias.name) {
                        // Go's `type Lines []Line` is a type of its own, with
                        // the elements of what it is made of.
                        say(FactKind::Type, Some(String::new()));
                        say(FactKind::Supertype, of(stands_for));
                    } else if parts.iter().any(|part| part.trim().starts_with('{')) {
                        // TypeScript's `type Props = Named & { cart: Cart }`.
                        let given = parameters.get(&alias.name).cloned();
                        say(FactKind::Type, Some(given.unwrap_or_default()));
                        for part in parts.iter().filter(|part| !part.trim().starts_with('{')) {
                            say(FactKind::Supertype, of(part));
                        }
                    } else if stands_for.is_empty() {
                        // Rust's `type Error;` of a trait, which each of its
                        // implementations tells.
                        say(FactKind::Alias, Some(Chain::untold().encode()));
                    } else {
                        say(FactKind::Alias, of(stands_for));
                    }
                }
                Entity::Module(module) if matches!(self.language, "ruby" | "rust") => {
                    facts.push(TypeFact {
                        name: module.name.clone(),
                        owner: member_of(entity),
                        kind: if self.language == "ruby" {
                            FactKind::Type
                        } else {
                            FactKind::Module
                        },
                        gives: String::new(),
                    });
                }
                _ if entity.is_type_definition() => {
                    facts.push(TypeFact {
                        name: entity.name().to_string(),
                        owner: member_of(entity),
                        kind: FactKind::Type,
                        gives: parameters.get(entity.name()).cloned().unwrap_or_default(),
                    });
                    let doc = documents.then(|| doc_of(&entity.location())).flatten();
                    let members = doc.map(|doc| documented::members(doc, self.language));
                    for (kind, name, ty) in members.into_iter().flatten() {
                        facts.extend(Chain::typed(&ty).map(|chain| TypeFact {
                            name,
                            owner: Some(entity.name().to_string()),
                            kind,
                            gives: chain.encode(),
                        }));
                    }
                }
                _ => {}
            }
        }
        // Fields and the file's variables; a field's declared type before what
        // code assigns to it.
        let mut values: Vec<(TypeFact, bool)> = Vec::new();
        let mut value =
            |name: &str, owner: Option<String>, given: &Given<'t>, chain: Option<Chain>| {
                let Some(chain) = chain else { return };
                values.push((
                    TypeFact {
                        name: name.to_string(),
                        owner,
                        kind: FactKind::Value,
                        gives: chain.encode(),
                    },
                    matches!(given.source, Source::Typed(_)),
                ));
            };
        for (name, binding) in &self.names {
            let scope = self.scopes[binding.scope];
            let owner = match scope.kind {
                ScopeKind::File => None,
                ScopeKind::Type => match type_at(binding.from.saturating_sub(1).max(scope.start)) {
                    Some(owner) => Some(owner),
                    None => continue,
                },
                ScopeKind::Function | ScopeKind::Block => continue,
            };
            value(name, owner, &binding.given, self.value_of(binding));
        }
        for (name, given, node) in &self.assigned {
            let Some(owner) = type_at(node.start_byte()) else {
                continue;
            };
            value(name, Some(owner), given, self.chain_given(given));
        }
        let declared: HashSet<(String, Option<String>)> = values
            .iter()
            .filter(|(_, declared)| *declared)
            .map(|(fact, _)| (fact.name.clone(), fact.owner.clone()))
            .collect();
        facts.extend(
            values
                .into_iter()
                .filter(|(fact, is_declared)| {
                    *is_declared || !declared.contains(&(fact.name.clone(), fact.owner.clone()))
                })
                .map(|(fact, _)| fact),
        );
        // What a function that declares no type returns.
        for returned in &self.returned {
            let Some(Entity::Function(function)) = at_byte(returned.start_byte()) else {
                continue;
            };
            if function.return_type.is_some() || documented_return(function).is_some() {
                continue;
            }
            let value = if returned.kind().contains("return")
                || matches!(
                    returned.kind(),
                    "control_transfer_statement" | "jump_expression"
                ) {
                last_named_child(*returned)
            } else {
                Some(*returned)
            };
            if let Some(chain) = value.and_then(|value| self.chain(value)) {
                facts.push(TypeFact {
                    name: function.name.clone(),
                    owner: function.parent_class.clone(),
                    kind: FactKind::Function,
                    gives: chain.encode(),
                });
            }
        }
        facts.sort_unstable();
        facts.dedup();
        facts
    }

    /// Add to `facts` that what the functions among `entities` are put in is a
    /// type of its own, with them for its members: the constructor `View` of
    /// `View.prototype.lookup = …`, and the objects of the file.
    fn declare_objects(&self, entities: &[Entity], facts: &mut Vec<TypeFact>) {
        let mut say = |name: &str, kind: FactKind, gives: String| {
            facts.push(TypeFact {
                name: name.to_string(),
                owner: None,
                kind,
                gives,
            });
        };
        for (name, was) in &self.objects {
            say(name, FactKind::Type, String::new());
            if let Some(was) = was.as_ref().and_then(|was| self.chain_given(was)) {
                say(name, FactKind::Supertype, was.encode());
            }
        }
        let owners: HashSet<&str> = entities.iter().filter_map(entity_owner).collect();
        for entity in entities {
            if let Entity::Function(function) = entity
                && function.parent_class.is_none()
                && owners.contains(function.name.as_str())
            {
                say(&function.name, FactKind::Type, String::new());
            }
        }
    }

    /// The line and column of the byte `at`.
    fn position(&self, at: usize) -> Position {
        let line = self.lines.partition_point(|start| *start <= at);
        let column = at - self.lines.get(line - 1).copied().unwrap_or_default();
        (
            u32::try_from(line).unwrap_or(u32::MAX),
            u32::try_from(column).unwrap_or(u32::MAX),
        )
    }
}

/// The part of a type parameter's `bound` that says what members it has:
/// `Matcher` of `'static + Send + Matcher`.
fn telling_bound(bound: &str) -> Option<&str> {
    let bound = bound.trim().trim_start_matches(':');
    crate::parser::typing::written::split_top(bound, '+')
        .into_iter()
        .map(str::trim)
        .find(|bound| {
            !bound.is_empty()
                && !bound.starts_with(['\'', '?'])
                && !matches!(
                    *bound,
                    "any"
                        | "comparable"
                        | "Send"
                        | "Sync"
                        | "Sized"
                        | "Copy"
                        | "Clone"
                        | "Debug"
                        | "Default"
                        | "Unpin"
                )
        })
}

/// The enum and the variant a Rust pattern's path names: `Payment` and `Paid`
/// of `Payment::Paid`, where `shop::Cart` is a type of a module.
fn variant_of(path: &str) -> Option<(&str, &str)> {
    let (ty, variant) = path.rsplit_once("::")?;
    last_segment(ty)
        .starts_with(char::is_uppercase)
        .then_some((ty, variant))
}

/// Whether the loop clause `node` is a comprehension's.
fn around_is_comprehension(node: Node) -> bool {
    node.kind() == "for_in_clause"
}

/// The kinds of a function written as a value.
pub(super) fn is_lambda(kind: &str) -> bool {
    matches!(
        kind,
        "closure_expression"
            | "arrow_function"
            | "function_expression"
            | "function"
            | "lambda_expression"
            | "lambda_literal"
            | "lambda"
            | "anonymous_function"
            | "anonymous_function_creation_expression"
            | "anonymous_method_expression"
            | "fun_expression"
            | "func_literal"
            | "block_literal"
            | "generator_function"
            | "block"
            | "do_block"
    )
}

/// Whether Go's `declaration` of the type `name` makes it another's name
/// (`type Lines = []Line`), not a type of its own.
fn names_another(declaration: &str, name: &str) -> bool {
    declaration
        .split_once(name)
        .is_some_and(|(_, after)| after.trim_start().starts_with('='))
}

/// Whether what is directly in `around`, but for what it is joined with
/// (`Named & { … }`), is what a type alias stands for.
fn is_alias_of(around: &[(Node, usize)]) -> bool {
    around
        .iter()
        .rev()
        .map(|(node, _)| node.kind())
        .find(|kind| !matches!(*kind, "intersection_type" | "parenthesized_type"))
        == Some("type_alias_declaration")
}

/// Whether the lambda `node` names what it is given.
fn names_its_parameters(node: Node) -> bool {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .any(|child| child.kind().contains("parameters") || child.kind() == "lambda_function_type")
}

/// Where the scope of `node` ends: Dart's grammar ends a lambda before the
/// members and calls its value has, `(order) => order.total()`.
fn end_of(node: Node, language: &str) -> usize {
    let mut end = node.end_byte();
    if language != "dart" || node.kind() != "function_expression" {
        return end;
    }
    let mut around = node.parent();
    while let Some(outer) = around.filter(|outer| outer.start_byte() == node.start_byte()) {
        end = outer.end_byte();
        around = outer.parent();
    }
    end
}

/// The named children of `node` that are no comments.
fn named_children(node: Node<'_>) -> Vec<Node<'_>> {
    let mut cursor = node.walk();
    node.named_children(&mut cursor)
        .filter(|child| !child.is_extra())
        .collect()
}

/// The parts of the pattern `node`, each with its place; Rust's `_` takes one.
fn placed_parts(node: Node<'_>) -> Vec<(usize, Node<'_>)> {
    let mut cursor = node.walk();
    let mut at = 0;
    let mut parts = Vec::new();
    for child in node.children(&mut cursor) {
        if child.kind() == "," {
            at += 1;
        } else if child.is_named() && !child.is_extra() {
            parts.push((at, child));
        }
    }
    parts
}

/// The name at the bottom of a declarator or a wrapped pattern.
fn innermost_name(node: Node) -> Option<Node> {
    /// `struct_declarator` → `pointer_declarator` → … → the name.
    const MAX_DESCENT: usize = 6;
    let mut node = node;
    for _ in 0..MAX_DESCENT {
        if node.kind().ends_with("identifier") || node.kind() == "variable_name" {
            return Some(node);
        }
        node = node
            .child_by_field_name("declarator")
            .or_else(|| node.child_by_field_name("name"))
            .or_else(|| last_named_child(node))?;
    }
    None
}

/// The type VB.NET's `As New List(Of Order)(10)` names, read from its text to
/// the end of its declaration, as the grammar loses parts of it.
fn vb_type(clause: &str) -> String {
    let line = clause.lines().next().unwrap_or_default();
    let mut words = line.trim_start();
    let mut is_new = false;
    for word in ["As", "New"] {
        if let Some(rest) = words
            .get(..word.len())
            .filter(|start| start.eq_ignore_ascii_case(word))
            .and(words.get(word.len()..))
            .filter(|rest| rest.starts_with(char::is_whitespace))
        {
            words = rest.trim_start();
            is_new = word == "New";
        }
    }
    let name = words
        .find(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.')))
        .unwrap_or(words.len());
    let (name, rest) = words.split_at(name);
    let generic = rest
        .get(..4)
        .is_some_and(|start| start.eq_ignore_ascii_case("(of "));
    // `New Order()` makes one; without `New`, `Order()` is an array of them.
    if generic || (rest.starts_with("()") && !is_new) {
        let mut depth = 0usize;
        for (at, c) in rest.char_indices() {
            match c {
                '(' => depth += 1,
                ')' => {
                    depth -= 1;
                    if depth == 0 {
                        return format!("{name}{}", &rest[..=at]);
                    }
                }
                _ => {}
            }
        }
    }
    name.to_string()
}
/// Whether the C-family parameter `node` is one of a function that is only
/// declared, or of a function's type: it names nothing anywhere.
fn is_of_a_declared_function(node: Node) -> bool {
    if !matches!(
        node.kind(),
        "parameter_declaration" | "optional_parameter_declaration"
    ) {
        return false;
    }
    let mut at = node.parent();
    while let Some(around) = at {
        match around.kind() {
            "parameter_list" => {}
            kind if kind.ends_with("_declarator") => {}
            // A lambda's, a template's, a `requires` expression's.
            "function_definition" => return false,
            "declaration"
            | "field_declaration"
            | "type_definition"
            | "type_descriptor"
            | "alias_declaration"
            | "friend_declaration"
            | "parameter_declaration"
            | "optional_parameter_declaration" => return true,
            _ => return false,
        }
        at = around.parent();
    }
    false
}
