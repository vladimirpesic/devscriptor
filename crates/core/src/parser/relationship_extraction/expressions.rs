//! What an expression gives, as steps from a type or a name ([`Chain`]), in
//! each grammar's syntax: `Cart::new()` starts at the name `Cart` and takes
//! what its `new()` gives; `self.carts[0]` starts at the object, takes its
//! `carts` and one of them.

use super::bindings::{Bindings, Bound, is_lambda};
use super::*;
use crate::parser::rust_macros::is_macro_call;
use crate::parser::typing::written::{full_name, number_type, split_top};
use crate::parser::typing::{Chain, Step};

/// The kinds of an expression around another that gives the same value:
/// parentheses, references, assertions that it is not null.
const TRANSPARENT: &[&str] = &[
    "parenthesized_expression",
    "paren_expression",
    "reference_expression",
    "expression",
    "argument",
    "value_argument",
    "non_null_expression",
    "null_assertion_expression",
    "postfix_unary_expression",
    "postfix_expression",
    "checked_expression",
    "ref_expression",
    "long_identifier_or_op",
    "pointer_expression",
    "satisfies_expression",
    "statement",
    "expression_statement",
    "unary_expression",
    "prefix_expression",
    "expression_list",
    "tuple_expression",
    "parenthesized_statements",
    "literal",
    "call_argument",
    "variable_reference",
];

/// The kinds that make a value of the type they name.
const MAKERS: &[&str] = &[
    "object_creation_expression",
    "new_expression",
    "instance_expression",
    "struct_expression",
    "composite_literal",
    "compound_literal_expression",
    "array_creation_expression",
];

/// The kinds that take one of what a value holds.
const INDEXED: &[&str] = &[
    "index_expression",
    "subscript_expression",
    "subscript",
    "element_access_expression",
    "array_access",
    "element_reference",
];

/// Methods that a value of any type has and that give the value itself, whose
/// function the index does not hold.
const MADE_BY: &[&str] = &[
    "make_unique",
    "make_shared",
    "make_any",
    "static_cast",
    "dynamic_cast",
    "const_cast",
    "reinterpret_cast",
    "static_pointer_cast",
    "dynamic_pointer_cast",
];

/// The kinds of Dart's expressions whose last operand a member that follows
/// them is of.
const DART_OPERATIONS: &[&str] = &[
    "logical_and_expression",
    "logical_or_expression",
    "equality_expression",
    "relational_expression",
    "additive_expression",
    "multiplicative_expression",
    "if_null_expression",
    "conditional_expression",
    "unary_expression",
    "assignment_expression",
];

/// Whether `&&` and `||` give one of their operands in `language`, not whether
/// it is true.
fn is_scripted(language: &str) -> bool {
    matches!(
        language,
        "javascript" | "typescript" | "tsx" | "vue" | "svelte" | "ruby"
    )
}

/// How deep an expression is read.
const MAX_DEPTH: usize = 24;

/// Whether `node` starts a path, and so names a module, a namespace or a type,
/// whatever the function around has under its name: `fmt` of C++'s
/// `fmt::format(fmt)`, `cart` of Rust's `cart::load()`.
fn starts_path(node: Node) -> bool {
    node.kind() == "namespace_identifier"
        || node.parent().is_some_and(|parent| {
            parent.kind() == "scoped_identifier"
                && parent.child_by_field_name("path").map(|path| path.id()) == Some(node.id())
        })
}

impl<'t> Bindings<'t> {
    /// What the expression `node` gives; `None` when the file does not tell.
    pub(super) fn chain(&self, node: Node<'t>) -> Option<Chain> {
        self.chain_at(node, 0)
    }

    fn chain_at(&self, node: Node<'t>, depth: usize) -> Option<Chain> {
        if depth > MAX_DEPTH {
            return None;
        }
        let inner = |node: Node<'t>| self.chain_at(node, depth + 1);
        let field = |name: &str| node.child_by_field_name(name);
        let kind = node.kind();
        match kind {
            // Rust's `self::load()` is this module's.
            "self" if self.is_path_start(node) => return None,
            "crate" | "super" if self.language == "rust" => return Chain::name(kind),
            "this" | "self" | "self_expression" | "this_expression" | "me_expression" => {
                return Some(Chain::own());
            }
            "super" | "super_expression" | "base" | "base_expression" => {
                return Chain::own().then(Step::Super);
            }
            "instance_variable" => {
                return Chain::own().then(Step::Member(self.text(node).to_string()));
            }
            // Java's `Cart.this`, in a class written in one of `Cart`'s members.
            "field_access"
                if self.language == "java"
                    && field("field").is_some_and(|name| name.kind() == "this") =>
            {
                return self.typed(field("object")?);
            }
            // Java's `Cart.class`, C#'s `typeof(Cart)`, Kotlin's `Cart::class`.
            // PHP's `Util\Cart`.
            "qualified_name" | "relative_name" if self.language == "php" => {
                return Some(Chain(vec![Step::Name(self.text(node).to_string())]));
            }
            "class_literal" if self.language == "java" => return Chain::typed("Class"),
            "typeof_expression" if self.language == "c_sharp" => return Chain::typed("Type"),
            "get_type_expression" => return Chain::typed("Type"),
            "type_of_expression" => return Chain::typed("Boolean"),
            "relative_scope" => {
                return match self.text(node).trim() {
                    "parent" => Chain::own().then(Step::Super),
                    _ => Some(Chain::own()),
                };
            }
            "await_expression" | "await" => {
                return inner(last_named_child(node)?)?.then(Step::Unwrapped);
            }
            // Rust's `load()?` gives what is there; Swift's `try load()` what it
            // gives.
            "try_expression" => {
                let value = inner(field("expr").or_else(|| last_named_child(node))?)?;
                return if self.language == "rust" {
                    value.then(Step::Unwrapped)
                } else {
                    Some(value)
                };
            }
            "ternary_expression" | "conditional_expression" => {
                let (first, second) = match (field("consequence"), field("alternative")) {
                    (Some(first), Some(second)) => (first, second),
                    // Python's `a if ready else b`.
                    _ if self.language == "python" => (node.named_child(0)?, node.named_child(2)?),
                    _ => (node.named_child(1)?, node.named_child(2)?),
                };
                return inner(first).or_else(|| inner(second));
            }
            // `found ?? Cart()`, `found or Cart()`: either.
            "binary_expression" | "boolean_operator" | "elvis_expression" | "binary"
            | "if_null_expression" => {
                let (left, right) = (node.named_child(0)?, last_named_child(node)?);
                let between = self
                    .content
                    .get(left.end_byte()..right.start_byte())?
                    .trim();
                let is_truth = matches!(
                    between,
                    "==" | "!=" | "===" | "!==" | "<" | ">" | "<=" | ">="
                ) || (matches!(between, "&&" | "||") && !is_scripted(self.language))
                    || (self.language == "vb_net"
                        && matches!(
                            between,
                            "=" | "<>" | "Is" | "IsNot" | "Like" | "AndAlso" | "OrElse"
                        ));
                if is_truth {
                    return Chain::typed("Boolean");
                }
                if between == "&" && self.language == "vb_net" {
                    return Chain::typed("String");
                }
                // `"total " + total` is a text.
                if between == "+"
                    && [left, right]
                        .iter()
                        .any(|side| side.kind().contains("string"))
                {
                    return Chain::typed("String");
                }
                return matches!(between, "??" | "||" | "or" | "?:" | "||=")
                    .then(|| inner(left).or_else(|| inner(right)))?;
            }
            "assignment_expression" | "assignment" => return inner(field("right")?),
            "named_expression" => return inner(field("value")?),
            "cast_expression"
            | "type_cast_expression"
            | "as_expression"
            | "type_assertion_expression"
            | "type_assertion"
            | "safe_cast_expression" => {
                let ty = match kind {
                    // TypeScript's `<Cart>found`.
                    "type_assertion" => {
                        let arguments = self.text(node.named_child(0)?);
                        return Chain::typed(arguments.trim_matches(['<', '>']));
                    }
                    "type_cast_expression" if self.language == "dart" => {
                        last_named_child(last_named_child(node)?)?
                    }
                    "as_expression" => field("right").or_else(|| last_named_child(node))?,
                    _ => field("type").or_else(|| last_named_child(node))?,
                };
                return self.typed(ty);
            }
            "list_comprehension" | "generator_expression" | "set_comprehension" => {
                return inner(field("body")?)?.then(Step::Listed);
            }
            "array" | "list" | "array_literal" | "list_literal" | "list_expression"
            | "array_expression" | "collection_literal" | "array_creation" => {
                return node
                    .named_child(0)
                    .and_then(inner)
                    .and_then(|first| first.then(Step::Listed))
                    .or_else(|| Chain::typed("[]"));
            }
            "dictionary" | "map_literal" | "hash" | "dictionary_literal" => {
                return Chain::typed("map");
            }
            "macro_invocation" => {
                return match self.text(field("macro")?) {
                    "vec" => Chain::typed("Vec"),
                    _ => None,
                };
            }
            _ => {}
        }
        if is_lambda(kind) && !(self.language == "ruby") {
            return Chain::typed("fn()");
        }
        // C#'s `new()` is of the type it is wanted as.
        if kind == "implicit_object_creation_expression" {
            return None;
        }
        if self.language == "fsharp"
            && let Some((function, arguments)) = applied(node, self.content)
        {
            return self.fsharp_gives(function, &arguments, depth);
        }
        if kind.contains("string") && kind != "string_type" {
            // `"%s" % x` and an interpolated one alike are strings.
            return Chain::typed("String");
        }
        if kind.contains("number")
            || kind.starts_with("integer")
            || kind.starts_with("float")
            || kind.starts_with("decimal")
            || kind.starts_with("real_")
            || kind.starts_with("int_")
        {
            return Chain::typed(number_type(self.text(node), self.language));
        }
        if kind.starts_with("char") && kind.ends_with("literal") {
            return Chain::typed("char");
        }
        if kind.starts_with("boolean") {
            return Chain::typed("Boolean");
        }
        if kind == "predefined_type" || (kind == "primitive_type" && self.language == "vb_net") {
            return Chain::name(full_name(self.text(node), self.language));
        }
        if MAKERS.contains(&kind) {
            return self.made(node, depth);
        }
        if INDEXED.contains(&kind) {
            let object = ["object", "value", "argument", "array", "base", "expression"]
                .into_iter()
                .find_map(field)
                .or_else(|| node.named_child(0))?;
            let index = last_named_child(node)?;
            let of = inner(object)?;
            // `orders[1..3]` and `orders[1:3]` are orders still.
            let index = self.text(index);
            let is_part = index.contains("..") || (self.language != "ruby" && index.contains(':'));
            return if is_part {
                Some(of)
            } else {
                of.then(Step::Element)
            };
        }
        if TRANSPARENT.contains(&kind) {
            // `!found`, `-total` are no longer what they are of.
            let text = self.text(node);
            if matches!(
                kind,
                "unary_expression" | "prefix_expression" | "pointer_expression"
            ) && text.starts_with(['!', '-', '+', '~'])
            {
                let of = last_named_child(node)
                    .filter(|_| !text.starts_with('!'))
                    .and_then(inner);
                return match of.as_ref().map(|chain| chain.0.as_slice()) {
                    Some([Step::Typed(_)]) => of,
                    _ if text.starts_with('!') => Chain::typed("Boolean"),
                    _ => Chain::typed("number"),
                };
            }
            let holds = if node.named_child_count() == 1 {
                node.named_child(0)
            } else {
                field("argument")
                    .or_else(|| field("target"))
                    .or_else(|| field("value"))
            }?;
            return inner(holds);
        }
        // Rust's and Swift's `pair.0`.
        if let Some(at) = last_named_child(node).filter(|at| at.kind() == "integer_literal")
            && kind == "field_expression"
        {
            return inner(node.named_child(0)?)?.then(Step::Member(self.text(at).to_string()));
        }
        if member_name(node).is_some() {
            let (object, name) = self.member(node)?;
            // C#'s and Kotlin's nullable value; Kotlin's class literal.
            return inner(object)?.then(Step::Member(name));
        }
        if matches_node_type(kind, &get_language_config(self.language).call_nodes)
            || kind == "invocation"
        {
            return self.called(node, depth);
        }
        if kind.ends_with("identifier")
            || kind.ends_with("identifier_expression")
            || NAME_KINDS.contains(&kind)
            || matches!(
                kind,
                "generic_name" | "generic_type" | "wildcard" | "global_variable"
            )
        {
            return self.named(node);
        }
        None
    }

    /// The value of the type `ty` writes: a parameter of the type or function
    /// around is of its bound.
    fn typed(&self, ty: Node<'t>) -> Option<Chain> {
        let text = self.text(ty);
        self.typed_as(text, ty.start_byte())
    }

    pub(super) fn typed_as(&self, text: &str, at: usize) -> Option<Chain> {
        let text = text.trim();
        // What a parameter's bound has: `S::Error`, with `S: Sink`.
        let (first, rest) = match text.find("::") {
            Some(end) if self.language == "rust" => text.split_at(end),
            _ => (text, ""),
        };
        match self.type_parameter(first, at) {
            Some(bound) => Chain::typed(&format!("{}{rest}", bound?)),
            None => Chain::typed(text),
        }
    }

    /// What the name `node` stands for.
    fn named(&self, node: Node<'t>) -> Option<Chain> {
        let node = if matches!(node.kind(), "generic_name" | "generic_type") {
            node.named_child(0)?
        } else {
            node
        };
        let text = self.text(node).trim();
        if node.kind() == "wildcard" && self.language == "scala" {
            return self.placeholder(node);
        }
        if starts_path(node) {
            return self.named_apart(text).unwrap_or_else(|| {
                if self.type_parameter(text, node.start_byte()).is_some() {
                    self.typed_as(text, node.start_byte())
                } else {
                    Chain::path(text)
                }
            });
        }
        self.named_as(text, node.start_byte())
    }

    /// What Scala's `_` stands for: what the call around the expression it is in
    /// passes a function given to it, `orders.map(_.total())`.
    fn placeholder(&self, node: Node<'t>) -> Option<Chain> {
        let mut inner = node;
        while let Some(around) = inner.parent() {
            if around.kind() == "arguments" && inner != node {
                let before = self.content.get(inner.start_byte()..node.start_byte())?;
                let is_placeholder = |part: &&str| part.trim() == "_";
                let at = before
                    .split(|c: char| !(c.is_alphanumeric() || c == '_'))
                    .filter(is_placeholder)
                    .count();
                return self.passed(around.parent()?, at);
            }
            if around.kind().ends_with("block") || around.kind().ends_with("body") {
                return None;
            }
            inner = around;
        }
        None
    }

    /// What F#'s `function` gives when applied to `arguments`: a method's or a
    /// function's result, and for a collection's module function what the
    /// method of its name gives of the collection, its last argument.
    fn fsharp_gives(
        &self,
        function: Node<'t>,
        arguments: &[Node<'t>],
        depth: usize,
    ) -> Option<Chain> {
        if let Some((_, method)) = collection_function(self.text(function)) {
            let collection = self.chain_at(*arguments.last()?, depth + 1)?;
            return collection.then(Step::Method(method.to_string()));
        }
        let mut applied = self.chain_at(function, depth + 1)?;
        if let Some(Step::Member(name)) = applied.0.last_mut() {
            let method = Step::Method(std::mem::take(name));
            applied.0.pop();
            return applied.then(method);
        }
        applied.then(Step::Call)
    }

    /// What `text`, written at the byte `at`, stands for: a name, `self`, what
    /// a lambda is given without naming it (Kotlin's `it`, Swift's `$0`).
    pub(super) fn named_as(&self, text: &str, at: usize) -> Option<Chain> {
        if let Some(own) = self.named_apart(text) {
            return own;
        }
        match self.lookup(text, at) {
            Bound::Here(chain) => chain,
            Bound::Free if self.type_parameter(text, at).is_some() => self.typed_as(text, at),
            Bound::Free
                if matches!(text, "it" | "_") && matches!(self.language, "kotlin" | "scala") =>
            {
                None
            }
            // Ruby's bare `cart` calls the method when no variable has its name.
            Bound::Free
                if self.language == "ruby" && text.starts_with(|c: char| c.is_lowercase()) =>
            {
                Chain::name(text)?.then(Step::Call)
            }
            Bound::Free => Chain::name(text),
        }
    }

    /// What `text` stands for when it is the language's word for the value or
    /// the type around, or for what that extends; `None` when it is a name.
    fn named_apart(&self, text: &str) -> Option<Option<Chain>> {
        let own = match (text.trim_start_matches('$'), self.language) {
            ("this", language) if !matches!(language, "rust" | "python" | "go" | "ruby") => {
                Some(Chain::own())
            }
            (
                "self",
                "rust" | "python" | "ruby" | "swift" | "php" | "objc" | "objective_c" | "fsharp",
            )
            | ("Self", "rust" | "swift")
            | ("cls", "python")
            | ("static", "php")
            | ("Me" | "MyClass", "vb_net") => Some(Chain::own()),
            ("base", "c_sharp") | ("MyBase", "vb_net") | ("parent", "php") => {
                Chain::own().then(Step::Super)
            }
            ("super", language) if !matches!(language, "rust" | "go" | "c" | "c_sharp") => {
                Chain::own().then(Step::Super)
            }
            _ => return None,
        };
        Some(own)
    }

    /// Whether `node` starts a path: Rust's `self::load()`.
    fn is_path_start(&self, node: Node<'t>) -> bool {
        self.language == "rust"
            && node
                .parent()
                .is_some_and(|parent| parent.kind() == "scoped_identifier")
    }

    /// The object and the name of the member `node`.
    fn member(&self, node: Node<'t>) -> Option<(Node<'t>, String)> {
        // C++'s `shop::Cart::create` is `Cart::create`, in `shop`; what the
        // standard library holds, `std::chrono::seconds`, stays its own.
        let mut node = node;
        let is_standard = self.text(node).trim_start_matches(':').starts_with("std::");
        while !is_standard
            && node.kind() == "qualified_identifier"
            && let Some(inner) = node
                .child_by_field_name("name")
                .filter(|name| name.kind() == "qualified_identifier")
        {
            node = inner;
        }
        let name = self.text(member_name(node)?).trim().trim_start_matches('$');
        // `base` and `this` are words of C#'s grammar, not nodes with names.
        let object = node
            .child(0)
            .filter(|first| first.is_named() || matches!(first.kind(), "base" | "this" | "super"))
            .or_else(|| node.named_child(0))?;
        // Dart's grammar reads `() => open && cart.total()` as a member of
        // `() => open && cart`.
        let object = if object.kind() == "function_expression" {
            let mut value = object
                .child_by_field_name("body")
                .filter(|body| body.kind() == "function_expression_body")
                .and_then(last_named_child)?;
            while DART_OPERATIONS.contains(&value.kind()) {
                value = last_named_child(value)?;
            }
            value
        } else {
            object
        };
        Some((object, name.to_string()))
    }

    /// What the member `node` is of: `cart` of `cart.total`.
    pub(super) fn object_of(&self, node: Node<'t>) -> Option<Chain> {
        self.chain(self.member(node)?.0)
    }

    /// What the call `node` is made on, and the name of its method.
    pub(super) fn called_member(&self, node: Node<'t>) -> Option<(Chain, String)> {
        let object = self.receiver(node)?;
        let name = extract_called_function_name(node, self.content);
        (!name.is_empty()).then_some((object, name))
    }

    /// The value the call `node` is made on: `cart` of `cart.total()`.
    /// `None` when it is on nothing or on what the file does not tell.
    pub(super) fn receiver(&self, node: Node<'t>) -> Option<Chain> {
        for field in ["object", "receiver", "scope"] {
            if let Some(object) = node.child_by_field_name(field) {
                return self.chain(object);
            }
        }
        if node.kind() == "cascade_call_expression" {
            return self.chain(cascaded(node)?);
        }
        let callee = callee_of(node)?;
        member_name(callee)?;
        let (object, _) = self.member(callee)?;
        self.chain(object)
    }

    /// What the call or the member `node` is made on, as written: `cart` of
    /// `cart.total()` and of `cart.total`.
    pub(super) fn object(&self, node: Node<'t>) -> Option<Node<'t>> {
        let object = self.object_node(node)?;
        // VB.NET's grammar has every value in an `expression`.
        Some(match object.kind() {
            "expression" if object.named_child_count() == 1 => object.named_child(0)?,
            _ => object,
        })
    }

    fn object_node(&self, node: Node<'t>) -> Option<Node<'t>> {
        ["object", "receiver", "scope"]
            .iter()
            .find_map(|field| node.child_by_field_name(field))
            .or_else(|| {
                let member = if member_name(node).is_some() {
                    node
                } else {
                    callee_of(node)?
                };
                member_name(member)?;
                Some(self.member(member)?.0)
            })
    }

    /// Whether what `node` starts with is a parameter or a variable of the
    /// function around it.
    pub(super) fn is_local(&self, node: Node<'t>) -> bool {
        let mut first = node;
        while let Some(child) = first.child(0) {
            first = child;
        }
        !starts_path(first) && self.binds_locally(self.text(first), node.start_byte())
    }

    /// What the call `node` gives: what is told of its function, else the type
    /// it is asked for.
    fn called(&self, node: Node<'t>, depth: usize) -> Option<Chain> {
        let gives = self.gives(node, depth);
        match self.asked_for(node) {
            Some(ty) => gives.unwrap_or_else(Chain::untold).then(Step::Or(ty)),
            None => gives,
        }
    }

    /// The type a call names to be given a value of: `Cart` of
    /// `injector.get(Cart)`, `mapper.readValue(json, Cart.class)`,
    /// `services.GetRequiredService<Cart>()`.
    fn asked_for(&self, node: Node<'t>) -> Option<String> {
        /// How the names of functions that give what they are asked for start.
        const GIVING: &[&str] = &[
            "get",
            "resolve",
            "require",
            "create",
            "deserialize",
            "read",
            "decode",
            "parse",
            "inject",
            "ensure",
            "fetch",
            "find",
            "load",
            "build",
            "provide",
            "make",
            "downcast",
            "collect",
            "to",
            "from",
            "as",
            "instantiate",
            "new",
        ];
        let name = extract_called_function_name(node, self.content).to_lowercase();
        if !GIVING
            .iter()
            .any(|start| name.trim_start_matches('_').starts_with(start))
        {
            return None;
        }
        let is_type = |text: &str| {
            text.starts_with(char::is_uppercase)
                && text.contains(char::is_lowercase)
                && text.chars().all(|c| c.is_alphanumeric() || c == '_')
        };
        if matches!(
            self.language,
            "c_sharp" | "kotlin" | "dart" | "scala" | "rust"
        ) {
            let called = self.text(callee_with_arguments(node)?);
            let written = called
                .trim_end()
                .strip_suffix(['>', ']'])
                .and_then(|called| {
                    let open = called.find(['<', '['])?;
                    Some(&called[open + 1..])
                });
            let written = written.or_else(|| {
                // Kotlin has them beside what is called.
                let mut cursor = node.walk();
                let arguments = node
                    .named_children(&mut cursor)
                    .find(|child| child.kind() == "type_arguments")?;
                Some(self.text(arguments).trim_matches(['<', '>']))
            });
            if let Some(written) = written {
                return (split_top(written, ',').len() == 1).then(|| written.trim().to_string());
            }
        }
        let arguments = node
            .child_by_field_name("arguments")
            .or_else(|| last_named_child(node))?;
        let mut cursor = arguments.walk();
        let given: Vec<&str> = arguments
            .named_children(&mut cursor)
            .map(|argument| self.text(argument).trim())
            .collect();
        for given in &given {
            let named = match self.language {
                "java" => given.strip_suffix(".class"),
                "kotlin" => given
                    .strip_suffix("::class.java")
                    .or(given.strip_suffix("::class")),
                "scala" => given
                    .strip_prefix("classOf[")
                    .and_then(|ty| ty.strip_suffix(']')),
                "swift" => given.strip_suffix(".self"),
                "php" => given.strip_suffix("::class"),
                _ => None,
            };
            if let Some(named) = named {
                return is_type(last_segment(named)).then(|| named.to_string());
            }
        }
        match (self.language, given.as_slice()) {
            ("python" | "javascript" | "typescript" | "tsx", [only]) if is_type(only) => {
                Some((*only).to_string())
            }
            _ => None,
        }
    }

    /// What is told of what the call `node` gives.
    fn gives(&self, node: Node<'t>, depth: usize) -> Option<Chain> {
        let inner = |node: Node<'t>| self.chain_at(node, depth + 1);
        // The grammar reads TypeScript's `await load<Cart>()` as a call of
        // `await load`.
        let waits =
            callee_with_arguments(node).is_some_and(|callee| callee.kind() == "await_expression");
        let once = |chain: Chain, waits: bool| {
            if waits {
                chain.then(Step::Unwrapped)
            } else {
                Some(chain)
            }
        };
        // Ruby's `Cart.new`, `@cart.items`; Java's, PHP's and Objective-C's
        // method calls name their object themselves.
        for field in ["object", "receiver", "scope"] {
            if let Some(object) = node.child_by_field_name(field) {
                let name = extract_called_function_name(node, self.content);
                let is_new = self.language == "ruby" && name == "new";
                let object = inner(object)?;
                return object.then(if is_new {
                    Step::Call
                } else {
                    Step::Method(name)
                });
            }
        }
        if self.language == "swift"
            && last_named_child(node).is_some_and(|suffix| self.text(suffix).starts_with('['))
        {
            return inner(node.named_child(0)?)?.then(Step::Element);
        }
        let callee = callee_of(node)?;
        let name = extract_called_function_name(node, self.content);
        if self.language == "rust" && is_macro_call(self.content, callee.end_byte()) {
            return match name.as_str() {
                "format" => Chain::typed("String"),
                "dbg" => inner(node.child_by_field_name("arguments")?.named_child(0)?),
                _ => None,
            };
        }
        if let Some(function) = self.local_function(callee) {
            return self.returned_by(function, depth + 1);
        }
        // A type given as an argument: Go's `make([]Order, 3)` and `new(Cart)`,
        // C++'s `std::make_unique<Cart>()` and `static_cast<Cart*>(found)`,
        // Scala's `found.asInstanceOf[Cart]`, Python's `cast(Cart, found)`.
        let arguments = || {
            node.child_by_field_name("arguments")
                .or_else(|| last_named_child(node))
        };
        match (self.language, name.as_str()) {
            ("go", "make" | "new") => return self.typed(arguments()?.named_child(0)?),
            ("python", "cast") => return self.typed(arguments()?.named_child(0)?),
            ("python", "super") => return Chain::own().then(Step::Super),
            ("vb_net", name) => {
                if let Some(ty) = converted_to(name) {
                    return Chain::typed(ty);
                }
            }
            ("javascript" | "typescript" | "tsx", _) => {
                if let Some(held) = self.kept(node, &name, depth) {
                    return held;
                }
            }
            _ => {}
        }
        let called = self.text(callee_with_arguments(node)?);
        if let Some(open) = called.find(['<', '['])
            && called.ends_with(['>', ']'])
            && (MADE_BY.contains(&name.as_str()) || name == "asInstanceOf")
        {
            return self.typed_as(&called[open + 1..called.len() - 1], node.start_byte());
        }
        // `std::move(cart)` is the cart.
        if matches!(name.as_str(), "move" | "forward") && called.starts_with("std::") {
            return inner(arguments()?.named_child(0)?);
        }
        if member_name(callee).is_some() {
            let (object, _) = self.member(callee)?;
            return once(inner(object)?.then(Step::Method(name))?, waits);
        }
        if MAKERS.contains(&callee.kind()) {
            return inner(callee);
        }
        // Java calls no value: `cart()` is the method, whatever `cart` is.
        if self.language == "java" {
            return Chain::name(&name)?.then(Step::Call);
        }
        once(inner(callee)?.then(Step::Call)?, waits)
    }

    /// What a component's call `node` of `name` keeps for it: React's
    /// `useState<Cart>()` gives the cart and what sets it, `useRef<Cart>()`
    /// has it as `current`, Vue's `ref<Cart>()` as `value`. `None` for any
    /// other call.
    fn kept(&self, node: Node<'t>, name: &str, depth: usize) -> Option<Option<Chain>> {
        let ty = || {
            let written = node.child_by_field_name("type_arguments")?;
            let written = self.text(written).trim();
            written.strip_prefix('<')?.strip_suffix('>')
        };
        let given = || {
            let value = node.child_by_field_name("arguments")?.named_child(0)?;
            if is_lambda(value.kind()) {
                self.returned_by(value, depth + 1)
            } else {
                self.chain_at(value, depth + 1)
            }
        };
        let typed = |ty: &str| self.typed_as(ty, node.start_byte());
        Some(match name {
            "useState" => ty()
                .and_then(typed)
                .or_else(given)
                .and_then(|kept| kept.then(Step::Listed)),
            "createContext" => ty().and_then(typed).or_else(given),
            "useMemo" | "useContext" => given(),
            "useRef" | "createRef" | "ref" | "shallowRef" => {
                let ty = ty()?;
                Chain::typed(&format!("{{ current: {ty}; value: {ty} }}"))
            }
            _ => return None,
        })
    }

    /// What the call `node` passes as the parameter `at` of a function given
    /// to it.
    pub(super) fn passed(&self, node: Node<'t>, at: usize) -> Option<Chain> {
        // F#'s `orders |> List.iter (fun order -> …)`; an option's function is
        // given what it holds.
        if let Some((function, arguments)) = (self.language == "fsharp")
            .then(|| applied(node, self.content))
            .flatten()
        {
            let (module, method) = collection_function(self.text(function))?;
            let method = if matches!(module, "Option" | "ValueOption") {
                "let"
            } else {
                method
            };
            return self
                .chain(*arguments.last()?)?
                .then(Step::Passed(method.to_string(), at));
        }
        if let Some((object, method)) = self.called_member(node) {
            return object.then(Step::Passed(method, at));
        }
        let callee = callee_of(node)?;
        if !callee.kind().ends_with("identifier") || node.child_by_field_name("object").is_some() {
            return None;
        }
        Chain::name(&format!("{}&{at}", self.text(callee)))?.then(Step::Call)
    }

    /// What calling the function written as `function` gives: the type it
    /// declares, else what its body ends in or returns last.
    fn returned_by(&self, function: Node<'t>, depth: usize) -> Option<Chain> {
        if let Some(ty) = function.child_by_field_name("return_type") {
            return self.typed(ty);
        }
        let mut value = function
            .child_by_field_name("body")
            .or_else(|| last_named_child(function))?;
        while value.kind().ends_with("block")
            || value.kind().contains("return")
            || matches!(value.kind(), "statements" | "function_expression_body")
        {
            value = last_named_child(value)?;
        }
        self.chain_at(value, depth + 1)
    }

    /// The value the expression `node` makes: `new Cart()`, `Cart { items }`,
    /// `&Cart{}`.
    fn made(&self, node: Node<'t>, depth: usize) -> Option<Chain> {
        let ty = ["type", "constructor", "name"]
            .into_iter()
            .find_map(|field| node.child_by_field_name(field))
            .or_else(|| node.named_child(0))?;
        // `new Map<string, Cart>()` says what it holds.
        if let Some(arguments) = node.child_by_field_name("type_arguments")
            && ty.kind() == "identifier"
            && matches!(self.lookup(self.text(ty), ty.start_byte()), Bound::Free)
        {
            let written = format!("{}{}", self.text(ty), self.text(arguments));
            return self.typed_as(&written, ty.start_byte());
        }
        // JavaScript names a class by an expression, which an import may bind.
        if ty.kind() == "identifier" && node.kind() == "new_expression"
            || member_name(ty).is_some() && node.kind() == "new_expression"
        {
            return self.chain_at(ty, depth + 1)?.then(Step::Call);
        }
        let made = self.typed(ty)?;
        if node.kind() == "array_creation_expression" && ty.kind() != "array_type" {
            return made.then(Step::Listed);
        }
        Some(made)
    }

    /// What the name at `token` among a Rust macro's arguments is a member of,
    /// read from the text before it, as tokens hold no expression: `cart` and
    /// `self.cart` of `format!("{}", self.cart.total())`.
    pub(super) fn before_token(&self, token: Node<'t>) -> Option<Chain> {
        let before = self.content.get(..token.start_byte())?;
        let (path, is_path) = match before.strip_suffix("::") {
            Some(path) => (path, true),
            None => (before.strip_suffix('.')?, false),
        };
        let start = path
            .rfind(|c: char| !(c.is_alphanumeric() || matches!(c, '_' | '.' | ':')))
            .map_or(0, |at| {
                at + path[at..].chars().next().map_or(1, char::len_utf8)
            });
        let mut names = path[start..]
            .split(['.', ':'])
            .filter(|name| !name.is_empty());
        if path.ends_with([')', ']', '?', '>']) {
            return None;
        }
        let first = names.next()?;
        let mut chain = if is_path {
            Chain::name(names.next_back().unwrap_or(first))?
        } else {
            self.named_as(first, token.start_byte())?
        };
        if !is_path {
            for name in names {
                chain = chain.then(Step::Member(name.to_string()))?;
            }
        }
        Some(chain)
    }
}

/// What F#'s expression `node` applies, and to what, in order; what `|>` hands
/// it comes last: `List.map`, `total` and `orders` of
/// `orders |> List.map total` and of `List.map total orders`.
pub(super) fn applied<'t>(node: Node<'t>, content: &str) -> Option<(Node<'t>, Vec<Node<'t>>)> {
    /// The function applied, what it is applied to, and what is piped to it.
    type Applied<'t> = (Node<'t>, Vec<Node<'t>>, Option<Node<'t>>);
    fn parts<'t>(node: Node<'t>, content: &str, depth: usize) -> Option<Applied<'t>> {
        if depth > MAX_DEPTH {
            return None;
        }
        let mut cursor = node.walk();
        let children: Vec<Node> = node
            .named_children(&mut cursor)
            .filter(|child| !child.is_extra())
            .collect();
        match (node.kind(), children.as_slice()) {
            ("application_expression", [first, rest @ ..]) if !rest.is_empty() => {
                let (function, mut arguments, piped) =
                    parts(*first, content, depth + 1).unwrap_or((*first, Vec::new(), None));
                arguments.extend(rest);
                Some((function, arguments, piped))
            }
            ("infix_expression", [left, between, right])
                if content.get(between.byte_range()) == Some("|>") =>
            {
                let (function, arguments, _) =
                    parts(*right, content, depth + 1).unwrap_or((*right, Vec::new(), None));
                Some((function, arguments, Some(*left)))
            }
            _ => None,
        }
    }
    let (function, mut arguments, piped) = parts(node, content, 0)?;
    arguments.extend(piped);
    Some((function, arguments))
}

/// The module and the name of F#'s function of a collection or an option
/// `path`: `List` and `iter` of `List.iter`.
fn collection_function(path: &str) -> Option<(&str, &str)> {
    let (module, name) = path.trim().split_once('.')?;
    (matches!(
        module,
        "List" | "Seq" | "Array" | "Set" | "Option" | "ValueOption" | "Map"
    ) && !name.contains('.'))
    .then_some((module, name))
}

/// The function a call names, without what is around it that adds nothing.
fn callee_of(node: Node) -> Option<Node> {
    let mut callee = callee_with_arguments(node)?;
    while let Some((_, field)) = CALLEE_WRAPPERS
        .iter()
        .find(|(kind, _)| *kind == callee.kind())
    {
        callee = match field {
            Some(field) => callee.child_by_field_name(field),
            None => last_named_child(callee),
        }?;
    }
    Some(callee)
}

/// [`callee_of`] with the type arguments it is called with.
fn callee_with_arguments(node: Node) -> Option<Node> {
    ["function", "target", "constructor", "macro"]
        .iter()
        .find_map(|field| node.child_by_field_name(field))
        .or_else(|| node.named_child(0))
}

/// The type VB.NET's conversion function `name` gives: `CInt(text)`.
fn converted_to(name: &str) -> Option<&'static str> {
    Some(match name {
        "CBool" => "Boolean",
        "CByte" => "Byte",
        "CChar" => "Char",
        "CDate" => "Date",
        "CDbl" => "Double",
        "CDec" => "Decimal",
        "CInt" => "Integer",
        "CLng" => "Long",
        "CObj" => "Object",
        "CSByte" => "SByte",
        "CShort" => "Short",
        "CSng" => "Single",
        "CStr" => "String",
        "CUInt" => "UInteger",
        "CULng" => "ULong",
        "CUShort" => "UShort",
        _ => return None,
    })
}
