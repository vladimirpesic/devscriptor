//! Type uses: the types a file's code names — of a parameter, a field, what a
//! function gives, a cast, a type argument — and those it reads a member of
//! (`Status` of `Status.Open`), each recorded as a use of the type.

use super::*;

/// How deep a tree is read.
const MAX_DEPTH: usize = 512;

/// What a node of a grammar is to a type's name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Role {
    /// Nothing.
    None,
    /// The name of a type: `type_identifier`.
    Name,
    /// What holds the name of a type, its last plain one, after what
    /// qualifies it: Kotlin's and Swift's `user_type`, Solidity's
    /// `user_defined_type`.
    Holder,
    /// What may be a type, by the place it is in: C#'s `identifier`.
    Placed,
    /// Python's `type`, any expression.
    Annotation,
    /// An annotation, which names a type: Java's `@Entity`.
    Marker,
    /// What is made on, or is a member of, something that may be a type: a
    /// call, `Status.Open`.
    Member,
    /// An import, whose names are recorded with it.
    Import,
}

/// The role of each kind of node of `tree`'s grammar, by its id.
fn roles(tree: &Tree, language: &str) -> Vec<Role> {
    let grammar = tree.language();
    let config = get_language_config(language);
    (0..grammar.node_kind_count())
        .map(|id| {
            let id = u16::try_from(id).unwrap_or(u16::MAX);
            if !grammar.node_kind_is_named(id) {
                return Role::None;
            }
            grammar
                .node_kind_for_id(id)
                .map_or(Role::None, |kind| role(kind, language, config))
        })
        .collect()
}

fn role(
    kind: &str,
    language: &str,
    config: &crate::parser::language_config::LanguageNodeConfig,
) -> Role {
    if language != "bash" && matches_node_type(kind, &config.import_nodes) {
        return Role::Import;
    }
    match (language, kind) {
        (
            "c" | "cpp" | "cuda" | "objc" | "objective_c" | "go" | "rust" | "java" | "scala"
            | "typescript" | "tsx",
            "type_identifier",
        ) => return Role::Name,
        ("kotlin" | "swift", "user_type")
        | ("dart", "type")
        | ("vb_net", "namespace_name")
        | ("fsharp", "long_identifier")
        | ("solidity", "user_defined_type")
        | ("graphql" | "php", "named_type") => return Role::Holder,
        ("c_sharp", "identifier") | ("php", "name" | "qualified_name") => return Role::Placed,
        ("python", "type") => return Role::Annotation,
        ("java", "annotation" | "marker_annotation") | ("c_sharp" | "php", "attribute") => {
            return Role::Marker;
        }
        _ => {}
    }
    if is_member_access(kind) || matches_node_type(kind, &config.call_nodes) {
        return Role::Member;
    }
    Role::None
}

/// Record the types `tree`'s code names, each a reference of the entity it is
/// named in, as its last name with what qualifies it. A type parameter is no
/// type, and one a language has of its own (`int`, `List`) is recorded only
/// where the file defines or imports its name. A supertype is recorded as one
/// ([`extract_class_hierarchy_relationships`]), and what a call makes
/// (`new Cart()`) as a call.
pub(super) fn record_type_uses<'a>(
    tree: &'a Tree,
    content: &'a str,
    language: &str,
    names: &LocalNames<'a>,
    line_index: &Extents,
    out: &mut Extraction,
) {
    let roles = roles(tree, language);
    let supertypes: std::collections::HashSet<(Uuid, String)> = out
        .refs
        .iter()
        .filter(|made| {
            matches!(
                made.kind,
                RelationshipType::Inherits | RelationshipType::Implements
            )
        })
        .map(|made| (made.source_id, made.target_name.clone()))
        .collect();
    let mut uses = TypeUses {
        content,
        language,
        names,
        found: Vec::new(),
    };
    let mut seen = std::collections::HashSet::<(Uuid, String, Option<String>, u32)>::new();
    let mut cursor = tree.walk();
    let mut depth = 0usize;
    loop {
        let node = cursor.node();
        let role = roles
            .get(usize::from(node.kind_id()))
            .copied()
            .unwrap_or(Role::None);
        uses.read(node, role);
        for (name, path, quoted) in std::mem::take(&mut uses.found) {
            let text = quoted.map_or_else(|| uses.name_of(name, role), str::to_string);
            let line = start_line(name);
            if uses.is_type(&text, name)
                && let Some(source_id) = find_containing_entity(name, line_index)
                && let Some(named) = names.type_named(
                    &text,
                    path,
                    name.start_byte(),
                    names.by_id.get(&source_id).copied(),
                )
                && !supertypes.contains(&(source_id, named.name.clone()))
                && seen.insert((source_id, named.name.clone(), named.qualifier.clone(), line))
            {
                link_type_use(source_id, &named.name, &named.seen, names, out);
                out.refs.push(SymbolRef {
                    source_id,
                    kind: RelationshipType::Uses,
                    target_name: named.name,
                    qualifier: named.qualifier,
                    receiver: None,
                    arguments: None,
                    given: None,
                    line,
                });
            }
        }
        if role != Role::Import && depth < MAX_DEPTH && cursor.goto_first_child() {
            depth += 1;
            continue;
        }
        while !cursor.goto_next_sibling() {
            if !cursor.goto_parent() {
                return;
            }
            depth -= 1;
        }
    }
}

/// Link the use of the type `name` from `source_id` to the file's `types` it
/// may be of.
fn link_type_use(
    source_id: Uuid,
    name: &str,
    types: &[&Entity],
    names: &LocalNames,
    out: &mut Extraction,
) {
    let (targets, candidates) = names.capped(types);
    out.relationships
        .extend(targets.iter().filter(|to| to.id() != source_id).map(|to| {
            let mut relationship = Relationship {
                source_id,
                target_id: to.id(),
                relationship_type: RelationshipType::Uses,
                metadata: Some(serde_json::json!({ "type_reference": name })),
            };
            relationship.mark_ambiguous(candidates);
            relationship
        }));
}

/// Reads the types nodes name.
struct TypeUses<'n, 'a> {
    content: &'a str,
    language: &'n str,
    names: &'n LocalNames<'a>,
    /// Those of the node read last, each with what qualifies it, and its name
    /// where that is but a part of its node.
    found: Vec<(Node<'a>, Option<String>, Option<&'a str>)>,
}

impl<'a> TypeUses<'_, 'a> {
    /// Note the types `node`, which has the role `role`, names itself.
    fn read(&mut self, node: Node<'a>, role: Role) {
        match role {
            Role::None | Role::Import => {}
            Role::Name => {
                if !is_declared(node) && !is_qualifying(node) && !is_made(node) {
                    let path = self.path_before(node);
                    self.found.push((node, path, None));
                }
            }
            Role::Holder => self.held(node),
            Role::Placed => {
                if in_type_place(node, self.language) {
                    self.named(node);
                }
            }
            Role::Annotation => self.annotated(node, 0),
            Role::Marker => {
                if let Some(name) = node
                    .child_by_field_name("name")
                    .or_else(|| node.named_child(0))
                {
                    self.named(name);
                }
            }
            Role::Member => {
                if let Some(object) = self.names.bindings.object(node) {
                    self.read_of(object);
                }
            }
        }
    }

    /// The type that `name`, of a node with the role `role`, is of: C#'s
    /// `[Column]` is of the type `ColumnAttribute`.
    fn name_of(&self, name: Node<'a>, role: Role) -> String {
        let text = node_text(name, self.content).trim_matches(['`', '\'', '"']);
        if role == Role::Marker
            && self.language == "c_sharp"
            && !text.ends_with("Attribute")
            && !self.names.types_by_name.contains_key(text)
        {
            return format!("{text}Attribute");
        }
        text.to_string()
    }

    /// The type a [`Role::Holder`] holds.
    fn held(&mut self, node: Node<'a>) {
        // F#'s `long_identifier` is any name; one in a type is a type's.
        if self.language == "fsharp"
            && !node.parent().is_some_and(|parent| {
                matches!(
                    parent.kind(),
                    "simple_type" | "generic_type" | "atomic_type" | "postfix_type"
                )
            })
        {
            return;
        }
        let mut cursor = node.walk();
        let name = node
            .named_children(&mut cursor)
            .filter(|child| {
                child.kind().ends_with("identifier")
                    || matches!(child.kind(), "name" | "qualified_name")
            })
            .last();
        if let Some(name) = name {
            if name.kind() == "qualified_name" {
                self.named(name);
            } else {
                if self.language == "vb_net" && is_made(node) {
                    return;
                }
                // VB.NET's `Cart.Line` names `Cart` too.
                if self.language == "vb_net"
                    && let Some(around) = name.prev_named_sibling()
                    && around.kind() == "identifier"
                {
                    let path = self.between(node.start_byte(), around.start_byte());
                    self.found.push((around, path, None));
                }
                let path = self.between(node.start_byte(), name.start_byte());
                self.found.push((name, path, None));
            }
        }
    }

    /// The type the name or path `node` is of.
    fn named(&mut self, node: Node<'a>) {
        let last = member_name(node).or_else(|| match node.kind() {
            "qualified_name" => node
                .child_by_field_name("name")
                .or_else(|| last_named_child(node)),
            kind if NAME_KINDS.contains(&kind) => Some(node),
            _ => None,
        });
        if let Some(name) = last {
            let mut start = node;
            // `Shop.Cart`, from either of its names.
            while let Some(parent) = start.parent()
                && parent.kind() == "qualified_name"
                && parent.end_byte() == node.end_byte()
            {
                start = parent;
            }
            let path = self.between(start.start_byte(), name.start_byte());
            self.found.push((name, path, None));
        }
    }

    /// The types a Python annotation names: `Cart | None`, `dict[str, Cart]`,
    /// `"Cart"`.
    fn annotated(&mut self, node: Node<'a>, depth: usize) {
        /// Deeper than any annotation is written.
        const MAX_DEPTH: usize = 16;
        if depth > MAX_DEPTH {
            return;
        }
        match node.kind() {
            "identifier" => self.found.push((node, None, None)),
            "attribute" => {
                if let Some(name) = node.child_by_field_name("attribute") {
                    let path = self.between(node.start_byte(), name.start_byte());
                    self.found.push((name, path, None));
                }
            }
            // `"dict[str, shop.Cart]"`, written before `Cart` is known.
            "string_content" => {
                let is_part = |c: char| c.is_alphanumeric() || matches!(c, '_' | '.');
                for text in node_text(node, self.content).split(|c| !is_part(c)) {
                    let (path, name) = match text.rsplit_once('.') {
                        Some((path, name)) => (Some(path.to_string()), name),
                        None => (None, text),
                    };
                    self.found.push((node, path, Some(name)));
                }
            }
            // An annotation in one is read as its own.
            "type" if depth > 0 => {}
            "type" | "generic_type" | "type_parameter" | "subscript" | "binary_operator"
            | "union_type" | "constrained_type" | "member_type" | "list" | "tuple"
            | "expression_list" | "string" => {
                let mut cursor = node.walk();
                let children: Vec<Node> = node.named_children(&mut cursor).collect();
                for child in children {
                    self.annotated(child, depth + 1);
                }
            }
            _ => {}
        }
    }

    /// The type that `object`, which a member is read of or called on, names:
    /// one written as types are, with a capital.
    fn read_of(&mut self, object: Node<'a>) {
        let name = if NAME_KINDS.contains(&object.kind())
            || matches!(object.kind(), "namespace_identifier" | "type_identifier")
        {
            Some(object)
        } else {
            member_name(object).or_else(|| {
                (object.kind() == "qualified_name")
                    .then(|| last_named_child(object))
                    .flatten()
            })
        };
        let Some(name) = name else { return };
        if name.kind() != "type_identifier"
            && self.is_named_as_type(node_text(name, self.content))
            && (name == object || self.is_path(object))
        {
            let path = self.between(object.start_byte(), name.start_byte());
            self.found.push((name, path, None));
        }
    }

    /// Whether `text` is written as types are, with a capital, or is one of the
    /// file's own .NET types that is not: a `vbErrors` of older code.
    fn is_named_as_type(&self, text: &str) -> bool {
        text.starts_with(char::is_uppercase)
            || (matches!(self.language, "c_sharp" | "vb_net")
                && self.names.types_by_name.contains_key(text)
                && !self.names.bound.contains(text))
    }

    /// Whether the member `object` may be a type's path rather than read of a
    /// value: `shop.Cart`, of an imported `shop`, but not Go's `field.Tag`.
    fn is_path(&self, object: Node<'a>) -> bool {
        let text = node_text(object, self.content);
        let head = text
            .split(|c: char| !(c.is_alphanumeric() || c == '_'))
            .next()
            .unwrap_or_default();
        head.starts_with(char::is_uppercase)
            || matches!(self.language, "rust" | "cpp" | "cuda" | "php")
            || self.names.bound.contains(head)
    }

    /// What a name that ends a path is qualified with: `http` of
    /// `http.Request`, `crate::cart` of `crate::cart::Cart`.
    fn path_before(&self, node: Node<'a>) -> Option<String> {
        let mut start = node;
        while let Some(parent) = start.parent()
            && matches!(
                parent.kind(),
                "scoped_type_identifier"
                    | "qualified_type"
                    | "stable_type_identifier"
                    | "nested_type_identifier"
                    | "qualified_identifier"
            )
            && parent.end_byte() == start.end_byte()
        {
            start = parent;
        }
        self.between(start.start_byte(), node.start_byte())
    }

    /// The path written from `start` to a name at `end`, without what
    /// separates the two.
    fn between(&self, start: usize, end: usize) -> Option<String> {
        /// Longer ones are no path.
        const MAX_LEN: usize = 128;
        let text = self.content.get(start..end)?.trim();
        // C++'s `::std::string` is `std`'s.
        let path = text
            .trim_end_matches(['.', ':', '\\', '/'])
            .trim_start_matches(':');
        // PHP's `\Cart` is of the root.
        if path.is_empty() && text.starts_with('\\') {
            return Some("\\".to_string());
        }
        (!path.is_empty() && path.len() <= MAX_LEN && !path.contains(char::is_whitespace))
            .then(|| path.to_string())
    }

    /// Whether `text`, named at `node`, may be a type a project defines.
    fn is_type(&self, text: &str, node: Node<'a>) -> bool {
        let is_known = || self.names.by_name.contains_key(text) || self.names.bound.contains(text);
        !text.is_empty()
            && text.starts_with(|c: char| c.is_alphabetic() || c == '_')
            && !matches!(
                text,
                "Self" | "self" | "static" | "parent" | "this" | "var" | "dynamic"
            )
            // Java's, and VB.NET's modifier.
            && !(text == "Override" && matches!(self.language, "java" | "vb_net"))
            && self
                .names
                .bindings
                .type_parameter(text, node.start_byte())
                .is_none()
            && (!crate::utils::type_helpers::is_primitive_type(text) || is_known())
    }
}

/// Whether the type name `node` is the name of what its parent declares,
/// rather than of a type it uses.
fn is_declared(node: Node) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    match parent.kind() {
        // C's `struct cart { … }` declares one, `struct cart *next` uses it.
        "struct_specifier" | "class_specifier" | "union_specifier" | "enum_specifier" => {
            parent.child_by_field_name("body").is_some() || is_alone(parent)
        }
        "type_definition" => in_field(node, "declarator") || in_field(node, "name"),
        // `T` of `<T>`, and TypeScript's of `infer T`.
        "type_parameter"
        | "infer_type"
        | "type_parameter_declaration"
        | "optional_type_parameter_declaration" => {
            in_field(node, "name") || parent.named_child(0) == Some(node)
        }
        "generic_type"
        | "template_type"
        | "qualified_type"
        | "qualified_identifier"
        | "scoped_type_identifier"
        | "nested_type_identifier"
        | "annotation" => false,
        _ => in_field(node, "name"),
    }
}

/// Whether the C++ class specifier `node` only says that there is one:
/// `class Cart;`.
fn is_alone(node: Node) -> bool {
    node.next_sibling().is_some_and(|next| next.kind() == ";")
        && node.prev_sibling().is_none_or(|previous| {
            !matches!(
                previous.kind(),
                "type_qualifier" | "storage_class_specifier"
            )
        })
        && !node
            .parent()
            .is_some_and(|parent| matches!(parent.kind(), "declaration" | "type_definition"))
}

/// Whether the type name `node` only qualifies another: Java's `Outer` of
/// `Outer.Inner`.
fn is_qualifying(node: Node) -> bool {
    node.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            "scoped_type_identifier" | "stable_type_identifier" | "nested_type_identifier"
        ) && parent.end_byte() != node.end_byte()
    })
}

/// Whether the type name `node` is of what a `new` makes, which it calls.
fn is_made(node: Node) -> bool {
    let mut named = node;
    while let Some(parent) = named.parent() {
        match parent.kind() {
            "generic_type" | "template_type" if parent.named_child(0) == Some(named) => {}
            "scoped_type_identifier"
            | "stable_type_identifier"
            | "nested_type_identifier"
            | "qualified_identifier"
                if parent.end_byte() == named.end_byte() => {}
            // VB.NET's `type`, around its name.
            "type" => {}
            "object_creation_expression" | "instance_expression" | "new_expression" => {
                // VB.NET's `As New Cart()` is a type written too, and its
                // `New Cart(8) {}` an array.
                return named_child_of_kind(parent, "array_literal").is_none()
                    && parent.parent().is_none_or(|of| of.kind() != "as_clause");
            }
            _ => return false,
        }
        named = parent;
    }
    false
}

/// Whether the name `node` is where its language writes a type.
fn in_type_place(node: Node, language: &str) -> bool {
    let mut node = node;
    let mut parent = node.parent();
    if language == "php" {
        return parent.is_some_and(|parent| {
            parent.kind() == "binary_expression"
                && in_field(node, "right")
                && parent
                    .child_by_field_name("operator")
                    .is_some_and(|operator| operator.kind() == "instanceof")
        });
    }
    // Out of `Shop.List<Order>`, from `List`.
    while let Some(around) = parent
        && (around.kind() == "generic_name" && around.named_child(0) == Some(node)
            || matches!(around.kind(), "qualified_name" | "alias_qualified_name")
                && around.end_byte() == node.end_byte())
    {
        node = around;
        parent = around.parent();
    }
    let Some(parent) = parent else { return false };
    match parent.kind() {
        "type_argument_list" | "explicit_interface_specifier" => true,
        // What `new` makes is called.
        "object_creation_expression" | "using_directive" | "attribute" => false,
        "as_expression" | "is_expression" => in_field(node, "right"),
        _ => in_field(node, "type") || in_field(node, "returns"),
    }
}
